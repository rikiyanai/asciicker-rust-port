//! The client session against the real C++ server. Build it with
//! `scripts/cp437_reference/build_server.sh` and run these with
//! `ASCIICKER_CPP_SERVER=<folder of server.exe> cargo test -p asciicker-sim --test cpp_server -- --ignored`.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asciicker_sim::client::*;
use asciicker_sim::protocol::*;
use asciicker_sim::transport::*;

/// The town: weapons near the start, and enemies.
const TOWN: &str = "assets/a3d/town.a3d";
/// Blocks, and nobody else.
const BLOCKS: &str = "assets/a3d/blocks.a3d";

fn server_folder() -> PathBuf {
    std::env::var_os("ASCIICKER_CPP_SERVER")
        .expect("ASCIICKER_CPP_SERVER is not set")
        .into()
}

/// The script names the folder after the product.
fn contract() -> Contract {
    if server_folder().ends_with("root") {
        Contract::root()
    } else {
        Contract::numabe()
    }
}

struct CppServer {
    process: Child,
    port: u16,
}

impl CppServer {
    fn start(map: &str, max_players: u8) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Self::start_at(port, map, max_players)
    }

    fn start_at(port: u16, map: &str, max_players: u8) -> Self {
        let folder =
            std::env::var("ASCIICKER_CPP_SERVER").expect("ASCIICKER_CPP_SERVER is not set");
        let folder = PathBuf::from(folder);
        // It stops when its standard input is closed, also when this program dies.
        let mut process = Command::new(folder.join("server.exe"))
            .args([
                map,
                "--port",
                &port.to_string(),
                "--max-players",
                &max_players.to_string(),
            ])
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        lines
            .find(|line| {
                line.as_ref()
                    .is_ok_and(|line| line.contains("listening on port"))
            })
            .expect("the server listens")
            .unwrap();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                if std::env::var_os("SERVER_LOG").is_some() {
                    println!("server: {line}");
                }
            }
        });
        Self { process, port }
    }

    fn stop(&mut self) {
        drop(self.process.stdin.take());
        let start = Instant::now();
        while self.process.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(10) {
                self.process.kill().unwrap();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn join(&self, name: &str) -> Player {
        self.join_with(contract(), name, "")
    }

    fn join_with(&self, contract: Contract, name: &str, skin: &str) -> Player {
        let address: ServerAddress = format!("127.0.0.1:{}", self.port).parse().unwrap();
        let connect: Connect = Box::new(move || Box::new(WsClient::connect(&address)));
        Player {
            session: ClientSession::new(connect, contract, name, skin),
            control: Control::default(),
            news: Vec::new(),
            start: Instant::now(),
            log: None,
        }
    }
}

impl Drop for CppServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Player {
    session: ClientSession,
    control: Control,
    news: Vec<News>,
    start: Instant,
    log: Option<Log>,
}

impl Player {
    fn frame(&mut self) {
        let now = self.start.elapsed().as_micros() as u64 + 1;
        if let Some(log) = &self.log {
            log.write(format_args!("frame {now}"));
        }
        self.session.update(now);
        for news in self.session.take_news() {
            if let News::Turned(yaw) = news {
                self.control.yaw = yaw;
            }
            self.news.push(news);
        }
        if let Some(log) = &self.log {
            let Control {
                force: [x, y, z],
                yaw,
                jump,
                ..
            } = self.control;
            log.write(format_args!("control {x} {y} {z} {yaw} {}", u8::from(jump)));
        }
        self.session.control(self.control);
        self.control.jump = false;
    }

    fn head_for(&mut self, goal: [f32; 3]) {
        let at = self.session.me().unwrap().state.pos;
        self.control.yaw = (at[0] - goal[0]).atan2(goal[1] - at[1]).to_degrees();
        let force = (distance(at, goal) / 10.0).clamp(0.2, 1.0);
        self.control.force = [0.0, force, 0.0];
    }

    fn walk_to(&mut self, goal: [f32; 3]) {
        let start = Instant::now();
        loop {
            let at = self.session.me().unwrap().state.pos;
            if distance(at, goal) < 3.0 {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "the way is blocked at {at:?}"
            );
            self.head_for(goal);
            self.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.control.force = [0.0; 3];
        play_for(&mut [self], 300);
    }
}

/// Runs everybody until something is true.
fn play_until(
    players: &mut [&mut Player],
    seconds: u64,
    what: &str,
    mut is_true: impl FnMut(&mut [&mut Player]) -> bool,
) {
    let start = Instant::now();
    loop {
        for player in players.iter_mut() {
            player.frame();
        }
        if is_true(players) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(seconds),
            "{what}: {:?}",
            players[0].session.phase()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn play_for(players: &mut [&mut Player], milliseconds: u64) {
    let start = Instant::now();
    play_until(players, 3600, "", |_| {
        start.elapsed() >= Duration::from_millis(milliseconds)
    });
}

fn is_playing(player: &Player) -> bool {
    *player.session.phase() == Phase::Playing
}

fn is_over(player: &Player) -> bool {
    matches!(player.session.phase(), Phase::Ended(_))
}

fn ending(mut player: Player) -> Ending {
    play_until(&mut [&mut player], 10, "refusal", |players| {
        is_over(players[0])
    });
    match player.session.phase() {
        Phase::Ended(ending) => ending.clone(),
        phase => panic!("{phase:?}"),
    }
}

fn distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    (from[0] - to[0]).hypot(from[1] - to[1])
}

#[test]
#[ignore = "needs the C++ server"]
fn two_players_meet() {
    let server = CppServer::start(TOWN, 5);
    let mut ann = server.join_with(contract(), "Ann O'Nym", "witch");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    let mut bob = server.join("");
    play_until(&mut [&mut ann, &mut bob], 5, "Bob joins", |players| {
        is_playing(players[1]) && players[0].session.world().actor(1).is_some()
    });
    play_for(&mut [&mut ann, &mut bob], 200);

    assert_eq!((ann.session.id(), bob.session.id()), (Some(0), Some(1)));
    assert_eq!(ann.session.world().name(1), Some("player"));
    assert_eq!(bob.session.world().name(0), Some("Ann O'Nym"));
    let joined = |id, name: &str| News::PlayerJoined {
        id,
        name: name.into(),
    };
    assert!(ann.news.contains(&joined(1, "player")));
    assert!(bob.news.contains(&joined(0, "Ann O'Nym")));
    for player in [&ann, &bob] {
        let world = player.session.world();
        assert_eq!(world.appearance(0).unwrap().subject_key, "witch_player");
        assert_eq!(world.appearance(1).unwrap().subject_key, "wallace_player");
        assert_eq!(player.session.joined().unwrap().max_players, 5);
        assert!(player.news.contains(&News::Turned(-57.4)));
        assert_eq!(world.items().count(), 8);
        // Every player has a companion.
        let companions = world.actors().filter(|actor| {
            let looks = world.appearance(actor.id);
            looks.is_some_and(|looks| looks.subject_key == "gromit_companion")
        });
        assert_eq!(companions.count(), 2);
    }

    // Ann runs, and Bob sees it.
    let start = ann.session.me().unwrap().state.pos;
    ann.control.force = [0.0, 1.0, 0.0];
    play_for(&mut [&mut ann, &mut bob], 1000);
    let there = ann.session.me().unwrap();
    assert!(distance(start, there.state.pos) > 30.0);
    assert!(distance(there.shown.pos, there.state.pos) < 10.0);
    assert_eq!(there.state.locomotion, locomotion::MOVING);
    let seen = bob.session.world().actor(0).unwrap();
    assert!(distance(seen.state.pos, there.state.pos) < 10.0);
    // 120 ms late.
    assert!((2.0..15.0).contains(&distance(seen.shown.pos, seen.state.pos)));
    ann.control.force = [0.0; 3];
    ann.control.jump = true;
    let ground = ann.session.me().unwrap().state.pos[2];
    play_until(&mut [&mut ann, &mut bob], 2, "the jump", |players| {
        let ann = players[1].session.world().actor(0).unwrap();
        ann.shown.pos[2] > ground + 40.0
    });
    play_for(&mut [&mut ann, &mut bob], 1500);
    let (own, seen) = (
        ann.session.me().unwrap(),
        bob.session.world().actor(0).unwrap(),
    );
    assert_eq!(own.state.pos, seen.state.pos);
    assert!(distance(own.shown.pos, own.state.pos) < 0.1);
    assert_eq!(seen.shown.pos, seen.state.pos);
    assert!((1..100).contains(&ann.session.lag_ms()));

    // The camera turns on the client; the server follows and does not turn it back.
    ann.news.clear();
    ann.control.yaw = 120.0;
    play_for(&mut [&mut ann, &mut bob], 1000);
    assert_eq!(ann.session.me().unwrap().state.yaw, 120.0);
    assert!(!ann.news.iter().any(|news| matches!(news, News::Turned(_))));

    let text = vec![b'x'; MAX_TALK];
    ann.session.say(&text);
    bob.session.say(b"h\x82llo");
    ann.session.next_skin();
    play_for(&mut [&mut ann, &mut bob], 500);
    for player in [&ann, &bob] {
        let said: Vec<(u16, &[u8])> = player
            .news
            .iter()
            .filter_map(|news| match news {
                News::Said { id, text, .. } => Some((*id, text.as_slice())),
                _ => None,
            })
            .collect();
        assert_eq!(said.len(), 2, "nobody hears themself twice");
        assert!(said.contains(&(0, &text)) && said.contains(&(1, b"h\x82llo")));
        let looks = player.session.world().appearance(0).unwrap();
        assert_eq!(looks.subject_key, "wallace_player");
    }

    bob.session.leave();
    play_until(&mut [&mut ann], 3, "Bob leaves", |players| {
        players[0].news.contains(&News::PlayerLeft {
            id: 1,
            name: "player".into(),
        })
    });
    assert!(ann.session.world().actor(1).is_none());
    assert_eq!(*bob.session.phase(), Phase::Ended(Ending::Left));
}

#[test]
#[ignore = "needs the C++ server"]
fn refusals_have_their_reasons() {
    let server = CppServer::start(BLOCKS, 3);
    let refused = |reason: RefuseReason| Ending::Refused {
        reason: reason as u8,
        version: contract().version,
    };
    let good = contract();
    let wrong = "0".repeat(64);
    let cases = [
        (
            Contract {
                version: 9,
                ..good.clone()
            },
            "Ann",
            RefuseReason::ContractVersion,
        ),
        (
            Contract {
                bundle_hash: wrong.clone(),
                ..good.clone()
            },
            "Ann",
            RefuseReason::BundleHash,
        ),
        (
            Contract {
                ids_lock_hash: wrong.clone(),
                ..good.clone()
            },
            "Ann",
            RefuseReason::IdsLockHash,
        ),
        (
            Contract {
                lut_hash: wrong,
                ..good.clone()
            },
            "Ann",
            RefuseReason::GlyphManifest,
        ),
        (good.clone(), "Zo\u{eb}", RefuseReason::NameInvalid),
    ];
    for (contract, name, reason) in cases {
        assert_eq!(
            ending(server.join_with(contract, name, "")),
            refused(reason)
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    let mut other = server.join("Ann");
    play_until(
        &mut [&mut ann, &mut other],
        5,
        "the second Ann",
        |players| is_over(players[1]),
    );
    assert_eq!(ending(other), refused(RefuseReason::NameDuplicate));

    std::thread::sleep(Duration::from_millis(200));
    let mut bob = server.join("Bob");
    play_until(&mut [&mut ann, &mut bob], 5, "Bob joins", |players| {
        is_playing(players[1])
    });
    // The third connection from one address is closed without a word.
    assert_eq!(ending(server.join("Cid")), Ending::Closed(Closed::Lost));

    let server = CppServer::start(BLOCKS, 1);
    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    // The server does not read the request before it closes, so the system may throw its answer away.
    let is_told = (0..10).any(|_| {
        let ending = ending(server.join("Bob"));
        ending == Ending::Closed(Closed::ServerFull)
    });
    assert!(is_told);
}

#[test]
#[ignore = "needs the C++ server"]
fn blocks_are_picked_up_held_and_placed() {
    let server = CppServer::start(BLOCKS, 2);
    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    let me = ann.session.me().unwrap().state.pos;
    let block = ann
        .session
        .world()
        .items()
        .filter(|item| item.definition == 420)
        .min_by(|a, b| distance(a.pos, me).total_cmp(&distance(b.pos, me)))
        .copied()
        .expect("a block");
    let id = block.item_id;
    assert_eq!(block.owner, NOBODY);
    let item = |player: &Player| *player.session.world().item(id).unwrap();

    // Too far away: nothing happens.
    ann.session.pick_up(id);
    play_for(&mut [&mut ann], 300);
    assert_eq!(item(&ann), block);
    ann.walk_to(block.pos);
    ann.session.pick_up(id);
    play_until(&mut [&mut ann], 2, "pick up", |players| {
        item(players[0]).owner == 0
    });
    assert_eq!(ann.session.owned_items().count(), 1);
    assert_eq!(item(&ann).state_flags & item_state::WORLD, 0);

    ann.session.use_item(id);
    play_until(&mut [&mut ann], 2, "hold", |players| {
        item(players[0]).state_flags & item_state::EQUIPPED != 0
    });
    assert_eq!(item(&ann).equip_slot, 308);
    // The companion may stand in the way; then somewhere else.
    for step in 1.. {
        assert!(step < 10, "no place for the block");
        ann.session.place_item(id);
        play_for(&mut [&mut ann], 300);
        if item(&ann).kind == item_change::PLACE {
            break;
        }
        ann.walk_to([block.pos[0], block.pos[1] - 8.0 * step as f32, 0.0]);
    }
    let placed = item(&ann);
    assert_eq!(placed.owner, NOBODY);
    let flags = item_state::WORLD | item_state::PLACED | item_state::COLLIDABLE;
    assert_eq!(placed.state_flags & flags, flags);
    assert_eq!(ann.session.owned_items().count(), 0);

    // Everybody who comes later learns of it.
    let mut bob = server.join("Bob");
    play_until(&mut [&mut ann, &mut bob], 5, "Bob joins", |players| {
        is_playing(players[1])
    });
    play_for(&mut [&mut ann, &mut bob], 200);
    let seen = item(&bob);
    assert_eq!(
        (seen.pos, seen.state_flags),
        (placed.pos, placed.state_flags)
    );

    // As near as the block lets her.
    ann.head_for(placed.pos);
    play_for(&mut [&mut ann, &mut bob], 500);
    ann.control.force = [0.0; 3];
    ann.session.pick_up(id);
    play_until(&mut [&mut ann, &mut bob], 2, "take back", |players| {
        item(players[1]).owner == 0
    });
    ann.session.drop_item(id);
    play_until(&mut [&mut ann, &mut bob], 2, "drop", |players| {
        item(players[1]).owner == NOBODY
    });
    // Weapons are not for these characters.
    let sword = *bob
        .session
        .world()
        .items()
        .find(|item| item.definition == 411)
        .unwrap();
    bob.walk_to(sword.pos);
    bob.session.pick_up(sword.item_id);
    play_for(&mut [&mut ann, &mut bob], 300);
    assert_eq!(
        bob.session.world().item(sword.item_id).unwrap().owner,
        NOBODY
    );
}

#[test]
#[ignore = "needs the C++ server"]
fn a_player_is_killed_and_lives_again() {
    let server = CppServer::start(TOWN, 2);
    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    // The enemies of the root server wait where they are; the others come.
    let waits = contract().wire == WireLayout::Root;
    play_until(&mut [&mut ann], 60, "death", |players| {
        let world = players[0].session.world();
        let enemy = world.actors().find(|actor| {
            let looks = world.appearance(actor.id);
            looks.is_some_and(|looks| looks.subject_key == "npc_spawn")
        });
        if let Some(pos) = enemy.map(|enemy| enemy.state.pos).filter(|_| waits) {
            players[0].head_for(pos);
        }
        players[0]
            .news
            .iter()
            .any(|news| matches!(news, News::Died { dead: 0, .. }))
    });
    ann.control = Control::default();
    let me = ann.session.me().unwrap().state;
    assert_eq!(
        (me.life, me.hp, me.presentation_kind),
        (life::DEAD, 0, presentation::DEATH)
    );
    let hits: Vec<(Damage, [f32; 3])> = ann
        .news
        .iter()
        .filter_map(|news| match news {
            News::Damage(damage, pos) => Some((*damage, *pos)),
            _ => None,
        })
        .collect();
    let total: i32 = hits
        .iter()
        .map(|(damage, _)| i32::from(damage.amount))
        .sum();
    assert!(total >= 100, "{hits:?}");
    // The server does not cut it off at 0 here.
    assert!(hits.last().unwrap().0.new_hp <= 0);
    assert!(
        hits.iter()
            .all(|(damage, _)| damage.attacker >= NPC_ID_BASE)
    );
    assert!(
        ann.news
            .iter()
            .any(|news| matches!(news, News::Swing(swing) if swing.target == 0))
    );
    assert!(
        ann.news
            .iter()
            .any(|news| matches!(news, News::Decal(decal) if decal.radius > 0.0))
    );
    play_until(&mut [&mut ann], 15, "respawn", |players| {
        players[0]
            .news
            .iter()
            .any(|news| matches!(news, News::Respawned { player: 0, .. }))
            && players[0].session.me().unwrap().state.life == life::ALIVE
    });
    let me = ann.session.me().unwrap();
    // An enemy may hit in the tick of the respawn.
    assert!(me.state.hp > 50);
    assert_eq!(me.shown.pos, me.state.pos, "nobody slides to the start");
}

#[test]
#[ignore = "needs the C++ server"]
fn a_restart_is_survived() {
    let mut server = CppServer::start(BLOCKS, 2);
    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    server.stop();
    play_until(&mut [&mut ann], 3, "the end", |players| {
        !is_playing(players[0])
    });
    assert_eq!(*ann.session.phase(), Phase::Reconnecting(1));
    let _server = CppServer::start_at(server.port, BLOCKS, 2);
    play_until(&mut [&mut ann], 20, "the new start", |players| {
        is_playing(players[0])
    });
}

/// The server pings every 30 seconds and gives up after 60.
#[test]
#[ignore = "needs the C++ server and 70 seconds"]
fn silent_clients_are_dropped_and_waiting_ones_are_not() {
    let server = CppServer::start(BLOCKS, 2);
    // The transport answers pings although the game does nothing.
    let mut ann = server.join("Ann");
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });

    let mut silent = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    silent
        .set_read_timeout(Some(Duration::from_secs(80)))
        .unwrap();
    silent
        .write_all(
            b"GET /ws/y8/ HTTP/1.1\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: a\r\n\
              Upgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
        )
        .unwrap();
    let start = Instant::now();
    let mut received = Vec::new();
    let mut pinged = None;
    let mut chunk = [0; 4096];
    while let Ok(size @ 1..) = silent.read(&mut chunk) {
        received.extend_from_slice(&chunk[..size]);
        if received.ends_with(&[0x89, 0]) {
            pinged.get_or_insert(start.elapsed());
        }
    }
    let seconds = |time: Duration| time.as_secs();
    assert!((25..=35).contains(&seconds(pinged.unwrap())), "{pinged:?}");
    assert!(
        (55..=70).contains(&seconds(start.elapsed())),
        "{:?}",
        start.elapsed()
    );
    std::thread::sleep(Duration::from_secs(70).saturating_sub(start.elapsed()));
    play_for(&mut [&mut ann], 500);
    assert!(is_playing(&ann));
}

/// Records what one player gets and sends for `tests/recorded_session.rs`: a death and a new
/// life, another player who comes, talks and goes, a walk and a jump.
#[test]
#[ignore = "writes tests/golden/net/numabe/session.txt.gz"]
fn record_session() {
    let server = CppServer::start(TOWN, 2);
    let log = Log::default();
    let address: ServerAddress = format!("127.0.0.1:{}", server.port).parse().unwrap();
    let recorder = log.clone();
    let connect: Connect = Box::new(move || {
        Box::new(Recorder {
            transport: WsClient::connect(&address),
            log: recorder.clone(),
        })
    });
    let mut ann = Player {
        session: ClientSession::new(connect, contract(), "Ann", "witch"),
        control: Control::default(),
        news: Vec::new(),
        start: Instant::now(),
        log: Some(log.clone()),
    };
    play_until(&mut [&mut ann], 5, "Ann joins", |players| {
        is_playing(players[0])
    });
    // The enemies come to those who wait.
    play_until(&mut [&mut ann], 60, "a death and a new life", |players| {
        players[0]
            .news
            .iter()
            .any(|news| matches!(news, News::Respawned { player: 0, .. }))
    });
    let mut bob = server.join_with(contract(), "Bob", "grandma");
    play_until(&mut [&mut ann, &mut bob], 5, "Bob joins", |players| {
        is_playing(players[1])
    });
    play_for(&mut [&mut ann, &mut bob], 300);
    bob.session.say(b"Follow me");
    bob.control = Control {
        force: [0.0, 1.0, 0.0],
        jump: true,
        ..bob.control
    };
    play_for(&mut [&mut ann, &mut bob], 700);
    ann.control = Control {
        force: [0.25, 1.0, 0.0],
        jump: true,
        ..ann.control
    };
    play_for(&mut [&mut ann, &mut bob], 900);
    ann.control = Control {
        yaw: 100.0,
        ..ann.control
    };
    bob.control.force = [-0.5, 0.0, 0.0];
    play_for(&mut [&mut ann, &mut bob], 900);
    ann.control.force = [0.0; 3];
    play_for(&mut [&mut ann, &mut bob], 500);
    bob.session.leave();
    drop(bob);
    play_for(&mut [&mut ann], 500);

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/net/numabe/session.txt.gz"
    );
    let file = std::fs::File::create(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    file.write_all(log.0.lock().unwrap().as_bytes()).unwrap();
    file.finish().unwrap();
}

/// Lines: `frame <us>`, `connected`, `got <hex>`, `sent <hex>`, and
/// `control <force> <force> <force> <yaw> <jump>`.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);

impl Log {
    fn write(&self, line: std::fmt::Arguments) {
        writeln!(self.0.lock().unwrap(), "{line}").unwrap();
    }
}

struct Recorder {
    transport: WsClient,
    log: Log,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl ClientTransport for Recorder {
    fn poll(&mut self) -> Option<ClientEvent> {
        let event = self.transport.poll();
        match &event {
            Some(ClientEvent::Connected) => self.log.write(format_args!("connected")),
            Some(ClientEvent::Message(bytes)) => self.log.write(format_args!("got {}", hex(bytes))),
            Some(ClientEvent::Closed(_)) | None => {}
        }
        event
    }

    fn send(&mut self, message: Vec<u8>) -> bool {
        self.log.write(format_args!("sent {}", hex(&message)));
        self.transport.send(message)
    }

    fn close(&mut self) {
        self.transport.close();
    }
}
