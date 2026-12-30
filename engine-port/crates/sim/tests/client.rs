//! A client session against a server that plays a script.

use std::time::{Duration, Instant};

use asciicker_sim::client::*;
use asciicker_sim::protocol::*;
use asciicker_sim::transport::*;

const MS: u64 = 1000;

/// The server's side of the script.
struct Script {
    transport: Box<dyn ServerTransport>,
    contract: Contract,
    seq: u16,
    tick: u32,
}

impl Script {
    fn new(transport: impl ServerTransport + 'static) -> Self {
        Self {
            transport: Box::new(transport),
            contract: Contract::numabe(),
            seq: 0,
            tick: 1000,
        }
    }

    /// Everything the client has sent, without connects and disconnects.
    fn received(&mut self) -> Vec<ClientMessage> {
        std::iter::from_fn(|| self.transport.poll())
            .filter_map(|event| match event {
                ServerEvent::Message { bytes, .. } => Some(ClientMessage::decode(&bytes).unwrap()),
                _ => None,
            })
            .collect()
    }

    fn send(&mut self, message: ServerMessage) {
        assert!(self.transport.send(0, message.encode(), Delivery::Event));
    }

    fn snapshot(&mut self, full: bool, entities: &[SnapshotEntity]) {
        self.seq += 1;
        self.tick += 1;
        let snapshot = self
            .contract
            .snapshot(full, self.seq, self.tick, entities.to_vec());
        self.send(ServerMessage::Snapshot(snapshot));
    }
}

fn actor(id: u16, pos: [f32; 3]) -> SnapshotEntity {
    SnapshotEntity {
        id,
        entity_type: if id < NPC_ID_BASE {
            snapshot_type::PLAYER
        } else {
            snapshot_type::NPC
        },
        life: life::ALIVE,
        locomotion: locomotion::IDLE,
        presentation_kind: presentation::IDLE_WALK,
        state_flags: snapshot_state::ALIVE,
        pos,
        hp: 100,
        max_hp: 100,
        ..SnapshotEntity::default()
    }
}

fn newcomer(id: u16, name: &str) -> ServerMessage {
    ServerMessage::PlayerJoined(PlayerJoined {
        id,
        life: life::ALIVE,
        locomotion: locomotion::IDLE,
        presentation_kind: presentation::IDLE_WALK,
        name: name.into(),
        ..PlayerJoined::default()
    })
}

fn looks(id: u16, profile: u16) -> ServerMessage {
    ServerMessage::Appearance(Appearance {
        entity_type: if id < NPC_ID_BASE {
            appearance_type::PLAYER
        } else {
            appearance_type::NPC
        },
        entity_id: id,
        profile,
        ..Appearance::default()
    })
}

/// A session in memory that plays as id 0 since time 0.
fn playing() -> (Script, ClientSession) {
    let server = MemoryServer::new(5);
    let connector = server.connector();
    let mut session = ClientSession::new(
        Box::new(move || Box::new(connector.connect())),
        Contract::numabe(),
        "Ann",
        "witch",
    );
    let mut script = Script::new(server);
    assert_eq!(*session.phase(), Phase::Connecting);
    session.update(0);
    let join = script.contract.join_request("Ann", "witch");
    assert_eq!(script.received(), [ClientMessage::Join(Box::new(join))]);
    let joined = script.contract.joined(5, 0);
    script.send(ServerMessage::Joined(Box::new(joined)));
    session.update(0);
    assert_eq!(*session.phase(), Phase::Joined);
    script.snapshot(true, &[actor(0, [1.0, 2.0, 3.0])]);
    session.update(0);
    assert_eq!(*session.phase(), Phase::Playing);
    let sent = script.received();
    assert_eq!(sent, [ClientMessage::Ack(1)]);
    assert_eq!(session.me().unwrap().shown.pos, [1.0, 2.0, 3.0]);
    assert_eq!(
        session.take_news(),
        [News::Snapshot { tick: 1001 }, News::Turned(0.0)]
    );
    (script, session)
}

#[test]
fn input_leaves_at_the_pace_of_the_server() {
    let (mut script, mut session) = playing();
    let mut moves = Vec::new();
    for frame in 0..100 {
        session.update(frame * 10 * MS);
        session.control(Control {
            force: [0.0, 1.0, 0.0],
            yaw: 90.0,
            // Between two messages.
            jump: frame == 5,
            fly: false,
            ski: false,
        });
        moves.extend(script.received());
    }
    let expected: Vec<ClientMessage> = (1..=25)
        .map(|seq| {
            let flags = if seq == 3 || seq == 4 {
                move_flags::JUMP
            } else {
                0
            };
            ClientMessage::Move(MoveInput::new([0.0, 1.0, 0.0], 90.0, flags, seq))
        })
        .collect();
    assert_eq!(moves, expected);
}

#[test]
fn the_lag_is_measured() {
    let (_script, mut session) = playing();
    // The answer waits in memory until the next frame.
    session.update(100 * MS);
    session.update(142 * MS);
    assert_eq!(session.lag_ms(), 42);
}

#[test]
fn players_and_creatures_come_and_go() {
    let (mut script, mut session) = playing();
    let me = actor(0, [0.0; 3]);
    script.send(newcomer(1, "Bob"));
    script.send(looks(1, 201));
    script.send(looks(60, 200));
    script.snapshot(false, &[me, actor(1, [5.0; 3]), actor(60, [6.0; 3])]);
    session.update(MS);
    let world = session.world();
    assert_eq!(world.name(1), Some("Bob"));
    assert_eq!(world.appearance(1).unwrap().profile, 201);
    let ids: Vec<u16> = world.actors().map(|actor| actor.id).collect();
    assert_eq!(ids, [0, 1, 60]);
    assert!(!world.is_player(60));
    let joined = News::PlayerJoined {
        id: 1,
        name: "Bob".into(),
    };
    assert!(session.take_news().contains(&joined));

    // Out of sight, but its looks are not told again.
    let mut gone = actor(60, [0.0; 3]);
    gone.state_flags = snapshot_state::REMOVE;
    script.snapshot(false, &[me, gone]);
    session.update(2 * MS);
    assert!(session.world().actor(60).is_none());
    assert!(session.world().actor(1).is_some());
    assert!(session.world().appearance(60).is_some());

    // An unknown player, and one that a full snapshot does not list.
    script.snapshot(true, &[me, actor(3, [7.0; 3])]);
    session.update(3 * MS);
    assert!(session.world().actor(1).is_none());
    assert_eq!(session.world().name(1), None);
    assert_eq!(session.world().name(3), Some("P3"));
    script.send(ServerMessage::PlayerLeft(3));
    session.update(4 * MS);
    let left = News::PlayerLeft {
        id: 3,
        name: "P3".into(),
    };
    assert!(session.take_news().contains(&left));

    // A slot that is taken again starts empty.
    script.send(newcomer(4, "Cid"));
    script.send(looks(4, 201));
    script.send(newcomer(4, "Dan"));
    session.update(5 * MS);
    assert_eq!(session.world().name(4), Some("Dan"));
    assert!(session.world().appearance(4).is_none());
}

#[test]
fn bad_snapshots_and_entities_are_skipped() {
    let (mut script, mut session) = playing();
    let me = actor(0, [0.0; 3]);
    let far = actor(1, [0.0, 30_000.0, 0.0]);
    let nowhere = actor(2, [f32::NAN, 0.0, 0.0]);
    let mut strange = actor(3, [0.0; 3]);
    strange.life = 9;
    script.snapshot(false, &[me, far, nowhere, strange]);
    session.update(MS);
    assert_eq!(session.world().actors().count(), 1);
    script.received();

    let latest = script.seq;
    for (seq, tick) in [(latest, 2000), (latest - 1, 2000), (latest + 1, 1000)] {
        let old = script
            .contract
            .snapshot(false, seq, tick, vec![actor(4, [0.0; 3])]);
        script.send(ServerMessage::Snapshot(old));
    }
    script
        .transport
        .send(0, b"nonsense".to_vec(), Delivery::Event);
    session.update(2 * MS);
    assert_eq!(session.world().actors().count(), 1);
    assert_eq!(script.received(), []);
}

#[test]
fn the_camera_follows_the_server_only_when_it_is_up_to_date() {
    let (mut script, mut session) = playing();
    let mut turned = |now, applied_input_seq, server_yaw, own_yaw| {
        let mut me = actor(0, [0.0; 3]);
        me.yaw = server_yaw;
        me.applied_input_seq = applied_input_seq;
        script.snapshot(false, &[me]);
        session.update(now);
        let yaw = own_yaw;
        session.control(Control {
            yaw,
            ..Control::default()
        });
        session
            .take_news()
            .iter()
            .any(|news| matches!(news, News::Turned(_)))
    };
    // The first message, number 1, says 50 degrees.
    assert!(!turned(MS, 0, 3.0, 50.0));
    // Too soon after the turn, then not the answer to the last message, then too small.
    assert!(!turned(50 * MS, 1, 0.0, 50.0));
    assert!(!turned(400 * MS, 1, 0.0, 50.0));
    assert!(!turned(800 * MS, 3, 46.0, 50.0));
    assert!(turned(1200 * MS, 4, 44.0, 50.0));
}

/// The game controls first and updates then, so the session learns of a slow frame only after it.
#[test]
fn a_turn_that_is_not_sent_yet_survives_a_slow_frame() {
    let (mut script, mut session) = playing();
    let mut frame = |now, yaw| {
        session.control(Control {
            yaw,
            ..Control::default()
        });
        // The server answers at once, with what it was told last.
        for message in script.received() {
            if let ClientMessage::Move(input) = message {
                let mut me = actor(0, [0.0; 3]);
                me.yaw = input.yaw();
                me.applied_input_seq = input.seq;
                script.snapshot(false, &[me]);
            }
        }
        script.snapshot(false, &[]);
        session.update(now);
        let news = session.take_news();
        news.iter().any(|news| matches!(news, News::Turned(_)))
    };
    assert!(!frame(1000 * MS, 0.0));
    assert!(!frame(1005 * MS, 0.0));
    // Too early for the next message, and then the picture takes long.
    assert!(!frame(1300 * MS, -15.0), "turned back");
    assert!(!frame(1310 * MS, -15.0));
    assert!(!frame(1600 * MS, 15.0));
}

#[test]
fn items_change_owners() {
    let (mut script, mut session) = playing();
    let item = |kind, item_id, owner| ItemChange {
        kind,
        item_id,
        owner,
        definition: 409,
        ..ItemChange::default()
    };
    script.received();
    for id in 0..200 {
        script.send(ServerMessage::ItemChange(item(
            item_change::DROP,
            1000 - id,
            NOBODY,
        )));
    }
    script.send(ServerMessage::ItemChange(item(item_change::PICKUP, 900, 0)));
    script.send(ServerMessage::ItemChange(item(
        item_change::EQUIP_SET,
        850,
        0,
    )));
    script.send(ServerMessage::ItemChange(item(
        item_change::REMOVE,
        999,
        NOBODY,
    )));
    session.update(MS);
    // More than the 128 that fit into the C++ client.
    assert_eq!(session.world().items().count(), 199);
    let owned: Vec<u16> = session.owned_items().map(|item| item.item_id).collect();
    assert_eq!(owned, [850, 900]);

    session.pick_up(900);
    session.pick_up(999);
    session.pick_up(901);
    session.use_item(900);
    session.attack();
    let requests: Vec<ClientMessage> = script.received();
    let action = |kind, item_id| {
        ClientMessage::Item(ItemAction {
            kind,
            item_id,
            pos: [0.0; 3],
        })
    };
    assert_eq!(
        requests[requests.len() - 3..],
        [
            action(item_action::PICKUP, 901),
            action(item_action::USE, 900),
            ClientMessage::Swing {
                target: NOBODY,
                debug: false
            },
        ]
    );
}

#[test]
fn fights_and_talk_are_reported() {
    let (mut script, mut session) = playing();
    script.send(newcomer(1, "Bob"));
    script.snapshot(
        false,
        &[actor(0, [0.0; 3]), actor(1, [5.0; 3]), actor(60, [6.0; 3])],
    );
    session.update(MS);
    session.take_news();
    let hit = |target| Damage {
        amount: 15,
        target,
        attacker: 0,
        new_hp: 0,
    };
    script.send(ServerMessage::Damage(hit(60)));
    script.send(ServerMessage::Damage(hit(61)));
    script.send(ServerMessage::Death { dead: 1, killer: 0 });
    script.send(ServerMessage::Talk {
        player: 1,
        text: b"ouch".to_vec(),
    });
    session.update(2 * MS);
    session.say(b"sorry");
    let said = |id, name: &str, text: &[u8], pos| News::Said {
        id,
        name: name.into(),
        text: text.into(),
        pos: Some(pos),
    };
    assert_eq!(
        session.take_news(),
        [
            News::Damage(hit(60), [6.0; 3]),
            News::Died { dead: 1, killer: 0 },
            said(1, "Bob", b"ouch", [5.0; 3]),
            said(0, "Ann", b"sorry", [0.0; 3]),
        ]
    );
    let state = session.world().actor(1).unwrap().state;
    assert_eq!((state.hp, state.life), (0, life::DEAD));
    assert_eq!(state.presentation_kind, presentation::DEATH);
    assert_eq!(state.started_tick, script.tick);
    assert!(
        script
            .received()
            .contains(&ClientMessage::Talk(b"sorry".to_vec()))
    );
}

#[test]
fn a_refusal_may_come_after_the_welcome() {
    let (mut script, mut session) = playing();
    script.send(script.contract.refusal(RefuseReason::NameDuplicate));
    script
        .transport
        .close(0, close_code::POLICY, "name_duplicate");
    session.update(MS);
    let Phase::Ended(ending) = session.phase() else {
        panic!("{:?}", session.phase());
    };
    assert_eq!(
        ending.to_string(),
        "This name is already in use on the server."
    );
}

#[test]
fn a_lost_connection_ends_the_session() {
    let (mut script, mut session) = playing();
    script.transport.close(0, close_code::INTERNAL, "oops");
    session.update(MS);
    assert!(matches!(
        session.phase(),
        Phase::Ended(Ending::Closed(Closed::ByServer { code: 1011, .. }))
    ));
}

/// The real thing: two servers, one after the other, at the same port.
#[test]
fn a_restarted_server_is_joined_again() {
    let bind = |port| {
        WsServer::bind(WsServerConfig {
            addr: ([127, 0, 0, 1], port).into(),
            max_players: 5,
            keepalive: true,
            limits: Limits::default(),
            page: None,
        })
        .unwrap()
    };
    let server = bind(0);
    let port = server.local_addr().port();
    let address: ServerAddress = format!("127.0.0.1:{port}").parse().unwrap();
    let mut session = ClientSession::new(
        Box::new(move || Box::new(WsClient::connect(&address))),
        Contract::numabe(),
        "Ann",
        "",
    );
    let mut script = Script::new(server);
    let mut now = 0;
    let mut play = |script: &mut Script, session: &mut ClientSession, step: u64| {
        let start = Instant::now();
        while *session.phase() != Phase::Playing {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
            now += step;
            session.update(now);
            for message in script.received() {
                if let ClientMessage::Join(join) = message {
                    assert_eq!(script.contract.check(&join), Ok(()));
                    let joined = script.contract.joined(5, 0);
                    script.send(ServerMessage::Joined(Box::new(joined)));
                    script.snapshot(true, &[actor(0, [1.0; 3])]);
                }
            }
        }
        now
    };
    let mut time = play(&mut script, &mut session, MS);
    script.transport.shutdown();
    drop(script);
    // Attempts while nobody listens are counted.
    let start = Instant::now();
    while !matches!(session.phase(), Phase::Reconnecting(3..)) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            session.phase()
        );
        std::thread::sleep(Duration::from_millis(1));
        time += 100 * MS;
        session.update(time);
    }
    assert!(session.me().is_none());
    let mut script = Script::new(bind(port));
    play(&mut script, &mut session, 200 * MS);
    assert_eq!(session.me().unwrap().state.pos, [1.0; 3]);
    session.leave();
    assert_eq!(*session.phase(), Phase::Ended(Ending::Left));
}

#[test]
fn a_session_can_be_shared_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<ClientSession>();
}
