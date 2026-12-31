//! What the recordings of the C++ server do not show: the socket code around it, and the rules
//! that this port has of its own.

use std::sync::Arc;
use std::time::Duration;

use super::player::{self, Phase};
use super::{Rng, Server, ServerConfig, blocks};
use crate::appearance::{ENTRY_EQUIPPED, Entry};
use crate::catalog::{self, item_id, kind, mount_id, profile_id, slot};
use crate::map_data::{EnemyGenerator, MapData, MapItem, PlayerStart};
use crate::movement;
use crate::movement::spherical::Sphere;
use crate::movement::testing::Flat;
use crate::protocol::{
    ClientMessage, Contract, ItemAction, ItemChange, Joined, MoveInput, NPC_ID_BASE, RefuseReason,
    ServerMessage, Snapshot, item_action, item_change, locomotion, move_flags, snapshot_state,
};
use crate::skins::Skins;
use crate::structures::{STRUCTURES, id};

use crate::transport::{
    ClientEvent, ClientTransport, Closed, Delivery, Health, MemoryClient, MemoryConnector,
    MemoryServer, ServerEvent, ServerTransport,
};

const START: [f32; 3] = [10.5, 20.5, 100.0];

fn map() -> MapData {
    MapData {
        player_start: Some(PlayerStart {
            pos: START,
            yaw: 0.0,
            dir: 0.0,
        }),
        ..MapData::default()
    }
}

fn config() -> ServerConfig {
    ServerConfig {
        max_players: 4,
        contract: Contract::numabe(),
        sphere: None,
        fly: false,
        skins: Skins::built_in(),
    }
}

fn start(config: ServerConfig, map: MapData) -> (Server, MemoryConnector) {
    let transport = MemoryServer::new(config.max_players.into());
    let connector = transport.connector();
    let transport = Box::new(transport);
    let server = Server::new(config, map, Arc::new(Flat(100)), transport, Rng::new(1));
    (server, connector)
}

struct Client(MemoryClient);

impl Client {
    fn join(connector: &MemoryConnector, name: &str, skin: &str) -> Self {
        let request = Contract::numabe().join_request(name, skin);
        let mut client = Self(connector.connect());
        client.send(ClientMessage::Join(Box::new(request)));
        client
    }

    fn send(&mut self, message: ClientMessage) {
        assert!(self.0.send(message.encode()));
    }

    fn act(&mut self, kind: u8, item_id: u16) {
        let pos = [0.0; 3];
        self.send(ClientMessage::Item(ItemAction { kind, item_id, pos }));
    }

    fn events(&mut self) -> Vec<ClientEvent> {
        std::iter::from_fn(|| self.0.poll()).collect()
    }

    fn messages(&mut self) -> Vec<ServerMessage> {
        let decode = |event| match event {
            ClientEvent::Message(bytes) => Some(ServerMessage::decode(&bytes).unwrap()),
            _ => None,
        };
        self.events().into_iter().filter_map(decode).collect()
    }

    fn joined(&mut self) -> Option<Box<Joined>> {
        self.messages()
            .into_iter()
            .find_map(|message| match message {
                ServerMessage::Joined(joined) => Some(joined),
                _ => None,
            })
    }

    fn snapshot(&mut self) -> Snapshot {
        let is_snapshot = |message| match message {
            ServerMessage::Snapshot(snapshot) => Some(snapshot),
            _ => None,
        };
        let messages = self.messages().into_iter();
        messages.filter_map(is_snapshot).next_back().unwrap()
    }

    /// Profile and skin of player 0 as it was told last.
    fn look(&mut self) -> Option<(u16, u16)> {
        let is_look = |message| match message {
            ServerMessage::Appearance(look) if look.entity_id == 0 => {
                Some((look.profile, look.skin))
            }
            _ => None,
        };
        self.messages().into_iter().filter_map(is_look).next_back()
    }

    fn item_changes(&mut self) -> Vec<ItemChange> {
        let is_change = |message| match message {
            ServerMessage::ItemChange(change) => Some(change),
            _ => None,
        };
        self.messages().into_iter().filter_map(is_change).collect()
    }
}

/// What a client that sent `message` first is told, and how the connection ended.
fn first_answer(message: Vec<u8>) -> (Vec<ServerMessage>, Closed) {
    let (mut server, connector) = start(config(), map());
    let _resident = Client::join(&connector, "resident", "");
    server.tick();
    let mut client = Client(connector.connect());
    assert!(client.0.send(message));
    server.tick();
    let mut closed = None;
    let mut messages = Vec::new();
    for event in client.events() {
        match event {
            ClientEvent::Connected => {}
            ClientEvent::Message(bytes) => messages.push(ServerMessage::decode(&bytes).unwrap()),
            ClientEvent::Closed(reason) => closed = Some(reason),
        }
    }
    (messages, closed.expect("the server ends the connection"))
}

#[test]
fn a_refused_client_only_learns_why() {
    let join = |change: &dyn Fn(&mut crate::protocol::JoinRequest)| {
        let mut request = Contract::numabe().join_request("newcomer", "");
        change(&mut request);
        ClientMessage::Join(Box::new(request)).encode()
    };
    let good = join(&|_| {});
    let cases = [
        (join(&|j| j.version = 3), RefuseReason::ContractVersion),
        (
            join(&|j| j.bundle_hash = "other".into()),
            RefuseReason::BundleHash,
        ),
        (join(&|j| j.name = "a\tb".into()), RefuseReason::NameInvalid),
        (
            join(&|j| j.name = "resident".into()),
            RefuseReason::NameDuplicate,
        ),
        // Joins of older clients are shorter or have another letter.
        (good[..100].to_vec(), RefuseReason::ContractVersion),
        (b"J old client".to_vec(), RefuseReason::ContractVersion),
    ];
    for (message, reason) in cases {
        let (messages, closed) = first_answer(message);
        assert_eq!(messages, [Contract::numabe().refusal(reason)]);
        let reason = reason.close_text().to_owned();
        assert_eq!(closed, Closed::ByServer { code: 1008, reason });
    }
}

#[test]
fn an_accepted_client_is_told_the_shape_of_the_world() {
    let (mut server, connector) = start(config(), map());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    let joined = client.joined().unwrap();
    assert_eq!((joined.id, joined.max_players), (0, 4));
    assert_eq!(joined.curvature.unwrap().kind, 0);

    let sphere = Sphere::new(1.0 / 250_000.0, [3.0, 4.0, 55.0]);
    let round = ServerConfig { sphere, ..config() };
    let (mut server, connector) = start(round, map());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    let curvature = client.joined().unwrap().curvature.unwrap();
    assert!(curvature.present);
    assert_eq!((curvature.kind, curvature.kappa), (1, 1.0 / 250_000.0));
    assert_eq!(curvature.anchor, [3.0, 4.0, 55.0]);
}

#[test]
fn players_begin_as_the_adventurer_and_step_through_all_skins() {
    let (mut server, connector) = start(config(), map());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    let first = client.look().unwrap();
    assert_eq!(first, (profile_id::ADVENTURER, 101));

    let mut seen = vec![first];
    for _ in 0..Skins::built_in().choices().count() {
        client.send(ClientMessage::NextSkin);
        for _ in 0..super::TICKS_PER_SECOND {
            server.tick();
        }
        seen.push(client.look().unwrap());
    }
    let profiles: Vec<u16> = seen.iter().map(|look| look.0).collect();
    let mut expected: Vec<u16> = Skins::built_in()
        .choices()
        .map(|(_, skin)| skin.profile)
        .collect();
    expected.push(profile_id::ADVENTURER);
    assert_eq!(profiles, expected);

    let mut witch = Client::join(&connector, "two", "witch");
    server.tick();
    let mut looks = witch.messages().into_iter().filter_map(|m| match m {
        ServerMessage::Appearance(look) if look.entity_id == 1 => Some(look.profile),
        _ => None,
    });
    assert_eq!(looks.next_back(), Some(205));
}

/// In C++ only the adventurer can do this.
#[test]
fn every_skin_wears_gear_rides_and_fights() {
    use item_id::{ARMOUR, HELMET, SHIELD, SWORD, WOLF};
    let gear = [ARMOUR, HELMET, SHIELD, SWORD, WOLF];
    let play = |skins: &'static Skins, name: &str| {
        let item = |(i, &definition): (usize, &u16)| MapItem {
            definition,
            style: 0,
            pos: START,
            story_id: i as i32 + 1,
        };
        let map = MapData {
            items: gear.iter().enumerate().map(item).collect(),
            ..map()
        };
        let (mut server, connector) = start(ServerConfig { skins, ..config() }, map);
        let mut client = Client::join(&connector, "one", name);
        server.tick();
        for id in 1..=gear.len() as u16 {
            client.act(item_action::PICKUP, id);
            server.tick();
        }
        let look = &server.player(0).unwrap().body.look;
        let mut worn: Vec<u16> = look.entries.iter().map(|entry| entry.item).collect();
        worn.sort_unstable();
        (worn, look.mount, look.swing_kind())
    };
    let mut all = gear;
    all.sort_unstable();
    for (name, _) in Skins::built_in().choices() {
        let worn = play(Skins::built_in(), name);
        assert_eq!(worn, (all.to_vec(), mount_id::WOLF, kind::ATTACK), "{name}");
        let is_adventurer = name == "adventurer";
        let worn = play(Skins::as_in_cpp(), name).0;
        assert_eq!(worn.len(), if is_adventurer { 5 } else { 0 }, "{name}");
    }
}

#[test]
fn snow_pickup_gates_speed_and_ski_patrol_attacks() {
    let (mut server, connector) = start(config(), map());
    server.snow_run = true;
    let mut client = Client::join(&connector, "skier", "adventurer");
    server.tick();
    let id = server
        .items
        .iter()
        .find(|i| i.kind.id == catalog::item_id::SKIS)
        .unwrap()
        .id;
    let robot = server.npcs.iter().position(|n| n.skier).unwrap();
    let start = server.npcs[robot].body.pos();
    let hp = server.players[0].as_ref().unwrap().body.hp;
    for seq in 1..=5 {
        if seq == 3 {
            client.act(item_action::PICKUP, id);
        }
        client.send(ClientMessage::Move(MoveInput::new(
            [0.0; 3],
            0.0,
            move_flags::SKI,
            seq,
        )));
        server.tick();
        if seq == 2 || seq == 5 {
            assert_eq!(server.players[0].as_ref().unwrap().body.on_skis, seq == 5);
        }
    }
    assert_eq!(
        server.items.iter().find(|i| i.id == id).unwrap().owner,
        Some(0)
    );
    assert_eq!(server.players[0].as_ref().unwrap().body.hp, hp);
    for _ in 0..300 {
        server.tick();
        if server.players[0].as_ref().unwrap().body.hp < hp {
            break;
        }
    }
    let patrol = &server.npcs[robot].body;
    assert_ne!(patrol.pos(), start);
    assert!(patrol.on_skis);
    assert_eq!(patrol.presentation.kind, kind::SKI_ATTACK);
    assert!(
        server.players[0].as_ref().unwrap().body.hp < hp,
        "patrol {:?} player {:?}",
        patrol.pos(),
        server.players[0].as_ref().unwrap().body.pos()
    );
}

#[test]
fn shared_equipment_is_picked_equipped_cast_and_replicated_for_every_player_skin() {
    let gear = [
        item_id::WITCH_HAT,
        item_id::WAND,
        item_id::BROOM,
        item_id::ARMOUR,
        item_id::SHIELD,
    ];
    for (alias, skin) in Skins::built_in().choices() {
        let items = gear
            .iter()
            .enumerate()
            .map(|(i, &definition)| MapItem {
                definition,
                style: 0,
                pos: START,
                story_id: i as i32 + 1,
            })
            .collect();
        let (mut server, connector) = start(config(), MapData { items, ..map() });
        let mut client = Client::join(&connector, "wearer", alias);
        server.tick();
        let mut watcher = Client::join(&connector, "observer", "adventurer");
        server.tick();
        watcher.messages();
        for id in 1..=gear.len() as u16 {
            client.act(item_action::PICKUP, id);
            server.tick();
        }
        let body = &server.player(0).unwrap().body;
        assert_eq!(body.look.skin, skin.id, "{alias}");
        assert_eq!(body.look.mount, mount_id::BROOM, "{alias}");
        assert_eq!(body.mount, movement::Mount::Bee, "{alias}");
        for id in gear {
            assert!(
                body.look.entries.iter().any(|e| e.item == id),
                "{alias}: missing {id}"
            );
        }
        assert!(watcher.messages().iter().any(|m|matches!(m,ServerMessage::Appearance(a) if a.entity_id==0 && a.mount==mount_id::BROOM && a.skin==skin.id)),"{alias}: observer did not receive the equipped appearance");
        // Flight is the real mount physics, with free-flight disabled in config().
        for seq in 1..=12 {
            client.send(ClientMessage::Move(MoveInput::new(
                [0.0, 1.0, 0.0],
                0.0,
                move_flags::JUMP,
                seq,
            )));
            server.tick();
        }
        assert!(
            server.player(0).unwrap().body.pos()[2] > START[2] + 20.0,
            "{alias}: broom did not lift off"
        );
        client.send(ClientMessage::Swing {
            target: crate::protocol::NOBODY,
            debug: false,
        });
        server.tick();
        assert_eq!(
            server.player(0).unwrap().body.presentation.kind,
            kind::ATTACK,
            "{alias}"
        );
        assert!(
            watcher
                .messages()
                .iter()
                .any(|m| matches!(m,ServerMessage::Swing(s) if s.weapon==item_id::WAND)),
            "{alias}: wand identity was lost on the wire"
        );
        client.act(item_action::DROP, 3);
        server.tick();
        assert_eq!(
            server.player(0).unwrap().body.look.mount,
            0,
            "{alias}: could not dismount"
        );
        assert!(
            server
                .player(0)
                .unwrap()
                .body
                .look
                .entries
                .iter()
                .any(|e| e.item == item_id::WITCH_HAT),
            "{alias}: dismount removed unrelated head equipment"
        );
    }
}

#[test]
fn revive_clears_the_last_ski_pose_before_the_next_movement_step() {
    let (mut server, connector) = start(config(), map());
    server.snow_run = true;
    let _client = Client::join(&connector, "skier", "adventurer");
    server.tick();
    server.players[0].as_mut().unwrap().body.on_skis = true;
    server.revive(0);
    assert!(!server.players[0].as_ref().unwrap().body.on_skis);
}

#[test]
fn everybody_who_can_be_chosen_skis_fights_on_skis_and_steps_off() {
    for (name, _) in Skins::built_in().choices() {
        let (mut server, connector) = start(config(), map());
        let mut client = Client::join(&connector, "skier", name);
        server.tick();
        let mut seq = 0;
        let mut play = |server: &mut Server, client: &mut Client, ahead, flags, ticks| {
            for _ in 0..ticks {
                seq += 1;
                client.send(ClientMessage::Move(MoveInput::new(
                    [0.0, ahead, 0.0],
                    0.0,
                    flags,
                    seq,
                )));
                server.tick();
            }
            let me = client.snapshot().entities.into_iter().find(|e| e.id == 0);
            let me = me.expect("the player sees themselves");
            (me.presentation_kind, me.locomotion)
        };
        let ski = move_flags::SKI;
        let (idle, moving) = (locomotion::IDLE, locomotion::MOVING);
        assert_eq!(
            play(&mut server, &mut client, 0.0, 0, 2),
            (kind::IDLE_WALK, idle)
        );
        assert_eq!(
            play(&mut server, &mut client, 0.0, ski, 2),
            (kind::SKI, idle),
            "{name}"
        );
        assert_eq!(
            play(&mut server, &mut client, 1.0, ski, 30),
            (kind::SKI, moving)
        );
        // Gliding is not pushing.
        assert_eq!(
            play(&mut server, &mut client, 0.0, ski, 2),
            (kind::SKI, idle)
        );
        let player = server.players[0].as_ref().unwrap();
        assert!(player.body.actor.state.vel[1] > 5.0);
        assert_eq!(
            play(&mut server, &mut client, 1.0, 0, 2),
            (kind::IDLE_WALK, moving)
        );

        let player = server.players[0].as_mut().unwrap();
        for id in [
            item_id::SWORD,
            item_id::ARMOUR,
            item_id::HELMET,
            item_id::SHIELD,
        ] {
            let item = Entry::worn(catalog::item(id).unwrap());
            assert!(player.body.look.wear(item), "{name}");
            assert!(Skins::built_in().is_complete(&player.body.look), "{name}");
        }
        client.send(ClientMessage::Swing {
            target: crate::protocol::NOBODY,
            debug: false,
        });
        assert_eq!(
            play(&mut server, &mut client, 0.0, ski, 1).0,
            kind::SKI_ATTACK,
            "{name}"
        );
    }
}

fn block_kind() -> &'static catalog::Item {
    catalog::ITEMS.iter().find(|i| i.block.is_some()).unwrap()
}

fn map_with_block() -> MapData {
    MapData {
        items: vec![MapItem {
            definition: block_kind().id,
            style: 0,
            pos: START,
            story_id: 7,
        }],
        ..map()
    }
}

#[test]
fn a_block_is_placed_where_the_player_looks() {
    let mut map = map_with_block();
    // East, away from the companion.
    map.player_start.as_mut().unwrap().dir = 90.0;
    let (mut server, connector) = start(config(), map);
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    client.act(item_action::PICKUP, 7);
    client.act(item_action::USE, 7);
    client.act(item_action::PLACE, 7);
    server.tick();
    let changes = client.item_changes();
    let placed = changes.iter().find(|c| c.kind == item_change::PLACE);
    let [x, y, _] = placed.expect("the block is placed").pos;
    let half = block_kind().block.as_ref().unwrap().half_width;
    assert!(x > START[0] + half, "not in front of the player: {x}");
    assert!((y - START[1]).abs() <= half, "beside the player: {y}");
}

/// Wherever one looks when placing a block, it can be taken back from there.
#[test]
fn a_block_that_was_just_placed_can_be_taken_back() {
    for facing in (0..360).step_by(15) {
        let (mut server, mut client, _) = start_with_items(&[420], facing as f32);
        client.act(item_action::USE, 1);
        client.act(item_action::PLACE, 1);
        server.tick();
        let changes = client.item_changes();
        assert!(
            changes.iter().any(|c| c.kind == item_change::PLACE),
            "{facing}"
        );
        // For a while nobody takes back what they let go of.
        (0..super::items::REGRAB_TICKS + 1).for_each(|_| server.tick());
        client.act(item_action::PICKUP, 1);
        server.tick();
        let changes = client.item_changes();
        assert!(
            changes.iter().any(|c| c.kind == item_change::PICKUP),
            "{facing}"
        );
    }
}

/// A server with a player at `START` who has these items, numbered from 1, and a watcher.
fn start_with_items(definitions: &[u16], facing: f32) -> (Server, Client, Client) {
    let item = |(id, &definition): (usize, &u16)| MapItem {
        definition,
        style: 0,
        pos: START,
        story_id: id as i32 + 1,
    };
    let mut map = MapData {
        items: definitions.iter().enumerate().map(item).collect(),
        ..map()
    };
    map.player_start.as_mut().unwrap().dir = facing;
    let (mut server, connector) = start(config(), map);
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    let watcher = Client::join(&connector, "two", "");
    for id in 1..=definitions.len() as u16 {
        client.act(item_action::PICKUP, id);
    }
    server.tick();
    client.item_changes();
    let far = [START[0] + 100.0, START[1], START[2]];
    server.player_mut(1).unwrap().body.teleport(far);
    for npc in &mut server.npcs {
        npc.body.teleport(far);
    }
    (server, client, watcher)
}

/// Like on a pier over the open sea.
#[test]
fn a_dropped_item_lies_at_the_feet_and_not_on_the_ground_below() {
    for beside in [[0.0; 2], [5000.0, 0.0]] {
        let (mut server, mut client, _watcher) = start_with_items(&[item_id::PILLAR], 0.0);
        let feet = [START[0] + beside[0], START[1] + beside[1], START[2] + 300.0];
        server.player_mut(0).unwrap().body.teleport(feet);
        client.act(item_action::DROP, 1);
        server.tick();
        let changes = client.item_changes();
        let dropped = changes.iter().find(|c| c.kind == item_change::DROP);
        let [x, y, z] = dropped.expect("the item is dropped").pos;
        // The player falls during the tick.
        assert!((z - feet[2]).abs() < 10.0, "{z} instead of {}", feet[2]);
        assert_eq!([x, y], [feet[0], feet[1]]);
    }
}

/// Takes an item in hand and places it. Returns what the watcher is told if that works.
fn place(server: &mut Server, [client, watcher]: [&mut Client; 2], id: u16) -> Option<ItemChange> {
    watcher.item_changes();
    client.act(item_action::USE, id);
    client.act(item_action::PLACE, id);
    server.tick();
    let mut changes = watcher.item_changes().into_iter();
    changes.find(|change| change.kind == item_change::PLACE)
}

#[test]
fn others_see_which_way_steps_were_placed() {
    for (facing, turn, [x, y]) in [
        (0.0, 0, [0.0, -1.0]),
        (88.0, 1, [1.0, 0.0]),
        (180.0, 2, [0.0, 1.0]),
        (-88.0, 3, [-1.0, 0.0]),
    ] {
        let (mut server, mut client, mut watcher) =
            start_with_items(&[item_id::STEPS, item_id::PILLAR], facing);
        let told = place(&mut server, [&mut client, &mut watcher], 1);
        let steps = blocks::told(&told.expect("the steps are placed")).unwrap();
        assert_eq!(steps.turn, turn, "facing {facing}");
        let rise = steps
            .boxes()
            .max_by(|a, b| a[1][2].total_cmp(&b[1][2]))
            .unwrap();
        let middle = |i: usize| (rise[0][i] + rise[1][i]) / 2.0 - steps.pos[i];
        assert_eq!(
            [middle(0), middle(1)],
            [3.0 * x, 3.0 * y],
            "facing {facing}"
        );

        client.act(item_action::PICKUP, 1);
        server.tick();
        let change = watcher.item_changes().pop().unwrap();
        assert_eq!((change.kind, change.owner), (item_change::PICKUP, 0));
        assert_eq!(change.state_flags, 0);
        assert!(server.blocks.iter().flatten().next().is_none());
    }
}

#[test]
fn blocks_are_stacked_on_up_to_four_others() {
    use item_id::*;
    for (definitions, tops) in [
        (vec![BLOCK; 6], vec![16.0, 32.0, 48.0, 64.0, 80.0]),
        (vec![PILLAR; 6], vec![128.0, 256.0, 384.0, 512.0, 640.0]),
        (vec![STEPS; 6], vec![40.0, 80.0, 120.0, 160.0, 200.0]),
        (vec![PILLAR, TALL_BLOCK, STEPS], vec![128.0, 168.0]),
        (
            vec![id("yy_wall"); 6],
            vec![128.0, 256.0, 384.0, 512.0, 640.0],
        ),
        (
            vec![PILLAR, id("yy_slab"), id("yy_doorway"), id("yy_slab")],
            vec![128.0, 144.0, 272.0],
        ),
        // What is slim stands on the middle treads.
        (vec![STEPS, PILLAR], vec![40.0, 158.0]),
    ] {
        let (mut server, mut client, mut watcher) = start_with_items(&definitions, 90.0);
        let mut placed = Vec::new();
        for id in 1..=definitions.len() as u16 {
            let told = place(&mut server, [&mut client, &mut watcher], id);
            placed.extend(told.map(|told| blocks::told(&told).unwrap()));
        }
        let heights: Vec<f32> = placed
            .iter()
            .map(|block| block.pos[2] + block.height - START[2])
            .collect();
        assert_eq!(heights, tops, "{definitions:?}");
        let first = placed[0].pos;
        assert!(
            placed.iter().all(|b| b.pos[..2] == first[..2]),
            "{placed:?}"
        );
    }
}

/// Where the player stands and looks to place each piece of a house of 12 by 12, whose first pillar
/// is at 0, 0, and where the piece goes. Always outside and on the ground.
const HOUSE: [(&str, [f32; 2], f32, [f32; 3]); 12] = [
    ("yy_pillar", [0.0, -4.0], 180.0, [0.0, 0.0, 0.0]),
    ("yy_wall", [6.0, -6.0], 180.0, [6.0, 0.0, 0.0]),
    ("yy_pillar", [12.0, -4.0], 180.0, [12.0, 0.0, 0.0]),
    ("yy_wall", [18.0, 6.0], 270.0, [12.0, 6.0, 0.0]),
    ("yy_pillar", [16.0, 12.0], 270.0, [12.0, 12.0, 0.0]),
    ("yy_wall", [6.0, 18.0], 0.0, [6.0, 12.0, 0.0]),
    ("yy_pillar", [0.0, 16.0], 0.0, [0.0, 12.0, 0.0]),
    ("yy_doorway", [-6.0, 6.0], 90.0, [0.0, 6.0, 0.0]),
    ("yy_slab", [0.0, -6.0], 180.0, [0.0, 0.0, 128.0]),
    ("yy_slab", [8.0, -6.0], 180.0, [8.0, 0.0, 128.0]),
    ("yy_slab", [-6.0, 8.0], 90.0, [0.0, 8.0, 128.0]),
    ("yy_slab", [8.0, 14.5], 0.0, [8.0, 8.0, 128.0]),
];

#[test]
fn a_block_goes_beside_who_is_in_the_way() {
    let (mut server, mut client, mut watcher) = start_with_items(&[item_id::BLOCK; 2], 90.0);
    let told = place(&mut server, [&mut client, &mut watcher], 1);
    let usual = told.expect("nobody is in the way").pos;
    client.act(item_action::PICKUP, 1);
    server.tick();

    server.player_mut(1).unwrap().body.teleport(usual);
    let told = place(&mut server, [&mut client, &mut watcher], 2);
    let aside = blocks::told(&told.expect("there is room beside the other player")).unwrap();
    let gap = [0, 1].map(|i| ((usual[i] - aside.pos[i]).abs() - aside.half_extent).max(0.0));
    assert!(
        gap[0].hypot(gap[1]) > 0.0,
        "{aside:?} is in the other player"
    );
    let away = [0, 1].map(|i| aside.pos[i] - START[i]);
    assert!(away[0].hypot(away[1]) < 14.0, "{aside:?} is far away");
}

#[test]
fn slabs_are_stacked_as_high_as_players_reach() {
    let (mut server, mut client, mut watcher) = start_with_items(&[id("yy_slab"); 12], 90.0);
    let mut next = |item| place(&mut server, [&mut client, &mut watcher], item);
    let heights: Vec<f32> = (1..=12)
        .filter_map(|item| Some(next(item)?.pos[2] - START[2]))
        .collect();
    let reach = catalog::structure("yy_slab").unwrap().block().reach;
    assert_eq!(heights.last(), Some(&reach), "{heights:?}");
}

#[test]
fn a_house_is_built_from_the_ground_and_taken_back() {
    let definitions = HOUSE.map(|(slug, ..)| id(slug));
    let (mut server, mut client, mut watcher) = start_with_items(&definitions, 0.0);
    // Places are the middles of squares.
    let origin = [START[0].floor() + 0.5, START[1].floor() + 0.5];
    let go = |server: &mut Server, [x, y]: [f32; 2], facing: f32| {
        let body = &mut server.player_mut(0).unwrap().body;
        body.teleport([origin[0] + x, origin[1] + y, START[2]]);
        body.actor.state.facing = facing;
    };
    for (item, (slug, from, facing, goal)) in (1..).zip(HOUSE) {
        go(&mut server, from, facing);
        let told = place(&mut server, [&mut client, &mut watcher], item).expect(slug);
        let [x, y, z] = told.pos;
        let place = [x - origin[0], y - origin[1], z - START[2]];
        assert_eq!(place, goal, "{item}: {slug}");
    }
    assert_eq!(server.blocks.iter().flatten().count(), HOUSE.len());

    for (item, (slug, from, facing, _)) in (1..).zip(HOUSE) {
        // The walls are gone when the last slab is taken, which is too far from outside.
        let closer = [0, 1].map(|i| from[i].clamp(-5.0, 13.5));
        go(&mut server, closer, facing);
        client.act(item_action::PICKUP, item);
        server.tick();
        let kinds: Vec<u8> = watcher.item_changes().iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [item_change::PICKUP], "{item}: {slug}");
    }
    assert_eq!(server.blocks.iter().flatten().count(), 0);
}

#[test]
fn a_slab_needs_something_below_it() {
    let (mut server, mut client, mut watcher) =
        start_with_items(&[item_id::PILLAR, id("yy_slab"), id("yy_slab")], 90.0);
    let mut next = |server: &mut Server, item| {
        let told = place(server, [&mut client, &mut watcher], item)?;
        Some(told.pos[2] - START[2])
    };
    assert_eq!(next(&mut server, 1), Some(0.0));
    // Onto the pillar even if the middle is a bit beside it.
    let [x, y, z] = START;
    let body = &mut server.player_mut(0).unwrap().body;
    body.teleport([x - 3.0, y + 3.0, z]);
    body.actor.state.facing = 90.0;
    assert_eq!(next(&mut server, 2), Some(128.0));
    // Beside the first slab nothing holds the second one.
    let body = &mut server.player_mut(0).unwrap().body;
    body.teleport([x + 6.0, y, z]);
    body.actor.state.facing = 90.0;
    assert_eq!(next(&mut server, 3), Some(0.0));
}

#[test]
fn weapons_break_blocks_if_the_server_wants_it() {
    use item_id::*;
    for block in STRUCTURES.iter().map(|structure| structure.item.id) {
        let (mut server, mut client, mut watcher) = start_with_items(&[block, SWORD], 90.0);
        place(&mut server, [&mut client, &mut watcher], 1).expect("the block is placed");
        let mut swing = |server: &mut Server| {
            client.send(ClientMessage::Swing {
                target: 0,
                debug: false,
            });
            // The next swing only counts after a while.
            std::thread::sleep(Duration::from_millis(410));
            server.tick();
            watcher.item_changes()
        };
        assert!(swing(&mut server).is_empty(), "blocks are safe at first");
        server.break_blocks = true;
        let changes: Vec<_> = (0..4).flat_map(|_| swing(&mut server)).collect();
        let kinds: Vec<u8> = changes.iter().map(|change| change.kind).collect();
        let (damaged, dropped) = (item_change::PLACE, item_change::DROP);
        assert_eq!(kinds, [damaged, damaged, dropped], "{block}");
        // It lies at the feet and can be placed again.
        assert_eq!(changes[2].pos, server.player(0).unwrap().body.pos());
        assert!(server.standing_blocks().next().is_none());
        client.act(item_action::PICKUP, 1);
        server.tick();
        watcher.item_changes();
        place(&mut server, [&mut client, &mut watcher], 1).expect("it is placed again");
    }
}

#[test]
fn weapons_break_only_the_nearest_block_ahead() {
    use item_id::*;
    for (facing, weapon, is_hit) in [
        (90.0, SWORD, true),
        (270.0, SWORD, false),
        (90.0, CROSSBOW, false),
    ] {
        let (mut server, mut client, mut watcher) = start_with_items(&[BLOCK, BLOCK, weapon], 90.0);
        server.break_blocks = true;
        for id in [1, 2] {
            place(&mut server, [&mut client, &mut watcher], id).expect("the block is placed");
        }
        server.player_mut(0).unwrap().body.actor.state.facing = facing;
        client.send(ClientMessage::Swing {
            target: 0,
            debug: false,
        });
        server.tick();
        let hit: Vec<u16> = watcher.item_changes().iter().map(|c| c.item_id).collect();
        // The upper block, so that it does not hang in the air afterwards.
        assert_eq!(
            hit,
            if is_hit { vec![2] } else { vec![] },
            "{facing} {weapon}"
        );
    }
}

/// A server with a player at `START` and either a companion or an enemy, `offset` away from the
/// player, among `blocks`, whose places count from `START` too.
fn with_npc(is_enemy: bool, offset: [f32; 2], blocks: &[(u16, [f32; 3], u8)]) -> (Server, Client) {
    let mut map = map();
    if is_enemy {
        map.enemy_generators.push(EnemyGenerator {
            pos: START,
            alive_max: 1,
            revive_min: 1,
            revive_max: 1,
            armor: 0,
            helmet: 0,
            shield: 0,
            sword: 1,
            crossbow: 0,
        });
    }
    let (mut server, connector) = start(config(), map);
    let client = Client::join(&connector, "one", "");
    server.tick();
    server.npcs.retain(|npc| npc.is_enemy() == is_enemy);
    assert_eq!(server.npcs.len(), 1);
    let [x, y, z] = START;
    let place = [x + offset[0], y + offset[1], z];
    server.npcs[0].body.teleport(place);
    server.blocks = (1u16..)
        .zip(blocks)
        .map(|(item, &(id, at, turn))| {
            let kind = catalog::item(id).unwrap().block.as_ref().unwrap();
            let pos = std::array::from_fn(|i| START[i] + at[i]);
            Some(blocks::placed(kind, item, pos, turn))
        })
        .collect();
    (server, client)
}

/// Whether an enemy who is kept at `offset` hurts a player who is kept at `START` within 5 seconds,
/// or the player the enemy.
fn hurts_across(
    attacker_is_enemy: bool,
    weapon: u16,
    offset: [f32; 2],
    blocks: &[(u16, [f32; 3], u8)],
) -> bool {
    let (mut server, mut client) = with_npc(true, offset, blocks);
    let item = catalog::item(weapon).unwrap();
    let place = [START[0] + offset[0], START[1] + offset[1], START[2]];
    let mut is_hurt = false;
    for tick in 0..150 {
        if attacker_is_enemy {
            server.npcs[0].body.look.wear(Entry::worn(item));
        } else {
            server.npcs[0].body.look.entries.clear();
            let player = &mut server.player_mut(0).unwrap().body;
            player.look.wear(Entry::worn(item));
            if tick % 30 == 0 {
                server.player_mut(0).unwrap().last_swing_at = None;
                client.send(ClientMessage::Swing {
                    target: 0,
                    debug: false,
                });
            }
        }
        server.npcs[0].body.teleport(place);
        let player = &mut server.player_mut(0).unwrap().body;
        player.teleport(START);
        player.hp = player::MAX_HP;
        server.npcs[0].body.hp = 50;
        server.tick();
        let victim = if attacker_is_enemy { 0 } else { NPC_ID_BASE };
        is_hurt |= client.messages().iter().any(
            |message| matches!(message, ServerMessage::Damage(damage) if damage.target == victim),
        );
    }
    is_hurt
}

#[test]
fn walls_stop_swords_and_bolts() {
    let wall = |slug, x, turn| (id(slug), [x, 0.0, 0.0], turn);
    for attacker_is_enemy in [true, false] {
        for (weapon, offset, blocks, is_hurt) in [
            (item_id::CROSSBOW, [8.0, 0.0], vec![], true),
            (
                item_id::CROSSBOW,
                [8.0, 0.0],
                vec![wall("yy_wall", 4.0, 1)],
                false,
            ),
            (
                item_id::CROSSBOW,
                [8.0, 0.0],
                vec![wall("yy_pillar", 4.0, 0)],
                false,
            ),
            // Through the opening, over a low block and past the end of a wall.
            (
                item_id::CROSSBOW,
                [8.0, 0.0],
                vec![wall("yy_doorway", 4.0, 1)],
                true,
            ),
            (
                item_id::CROSSBOW,
                [10.0, 0.0],
                vec![wall("tall_yy_block", 5.0, 0)],
                true,
            ),
            (
                item_id::CROSSBOW,
                [0.0, 8.0],
                vec![wall("yy_wall", 4.0, 1)],
                true,
            ),
            // As close as nobody can come with a wall in between, so that only the rule counts.
            (item_id::SWORD, [2.4, 0.0], vec![], true),
            (
                item_id::SWORD,
                [2.4, 0.0],
                vec![wall("yy_wall", 1.2, 1)],
                false,
            ),
        ] {
            assert_eq!(
                hurts_across(attacker_is_enemy, weapon, offset, &blocks),
                is_hurt,
                "enemy attacks: {attacker_is_enemy}, {weapon} over {offset:?}, {blocks:?}"
            );
        }
    }
}

/// With a crossbow it would be near enough to shoot from the other side.
#[test]
fn an_archer_behind_a_wall_comes_around_it() {
    let wall = [(id("yy_wall"), [4.0, 0.0, 0.0], 1)];
    let (mut server, _client) = with_npc(true, [8.0, 0.0], &wall);
    let crossbow = Entry::worn(catalog::item(item_id::CROSSBOW).unwrap());
    server.npcs[0].body.look.wear(crossbow);
    let is_hurt = (0..600).any(|_| {
        server.tick();
        let player = &mut server.player_mut(0).unwrap().body;
        player.teleport(START);
        player.hp < player::MAX_HP
    });
    assert!(is_hurt, "{:?}", server.npcs[0].body.pos());
}

/// Whoever defends a house does not wear it down.
#[test]
fn a_swing_that_hits_somebody_breaks_no_block() {
    use item_id::*;
    let (mut server, mut client, mut watcher) = start_with_items(&[BLOCK, SWORD], 90.0);
    server.break_blocks = true;
    place(&mut server, [&mut client, &mut watcher], 1).expect("the block is placed");
    let mut hits_block = |server: &mut Server, other: [f32; 3]| {
        server.player_mut(1).unwrap().body.teleport(other);
        server.player_mut(0).unwrap().last_swing_at = None;
        client.send(ClientMessage::Swing {
            target: 0,
            debug: false,
        });
        server.tick();
        !watcher.item_changes().is_empty()
    };
    let [x, y, z] = START;
    assert!(!hits_block(&mut server, [x, y + 2.0, z]));
    assert!(hits_block(&mut server, [x, y + 50.0, z]));
}

/// Runs until the NPC stops for a second, or for half a minute, with the player at `goal`. Returns
/// the place of the NPC, counted from `START` like the goal, and the greatest height on the way.
fn walk_of_npc(server: &mut Server, goal: [f32; 2]) -> ([f32; 3], f32) {
    let mut highest = 0.0f32;
    let mut still = 0;
    let mut last = [0.0; 3];
    for _ in 0..900 {
        server.tick();
        let player = server.player_mut(0).unwrap();
        player.body.hp = 100;
        player
            .body
            .teleport([START[0] + goal[0], START[1] + goal[1], START[2]]);
        let pos = server.npcs[0].body.pos();
        highest = highest.max(pos[2] - START[2]);
        still = if super::distance_squared(pos, last) < 1e-4 {
            still + 1
        } else {
            0
        };
        last = pos;
        if still == 30 {
            break;
        }
    }
    (std::array::from_fn(|i| last[i] - START[i]), highest)
}

/// A hill of steps, a tall block and steps down to the player.
const HILL: [(u16, [f32; 3], u8); 3] = [
    (item_id::STEPS, [22.0, 0.0, 0.0], 3),
    (item_id::TALL_BLOCK, [14.0, 0.0, 0.0], 0),
    (item_id::STEPS, [6.0, 0.0, 0.0], 1),
];

#[test]
fn companion_steps_clear_even_when_the_owner_walks_onto_it() {
    for offset in [[0.0, 0.0], [-2.0, 0.0], [0.0, 1.0], [4.0, 3.0]] {
        let (mut server, _client) = with_npc(false, offset, &[]);
        server.companion_spacing = true;
        let (end, _) = walk_of_npc(&mut server, [0.0; 2]);
        assert!(
            (5.95..9.0).contains(&end[0].hypot(end[1])),
            "{offset:?} -> {end:?}"
        );
    }
}

#[test]
fn solo_companion_recovers_when_pinned_beside_the_player() {
    for side in [-1.0, 1.0] {
        let (mut server, _client) = with_npc(false, [side * 3.0, 0.0], &[]);
        server.companion_spacing = true;
        server.player_mut(0).unwrap().intent.yaw = 0.0;
        let pin = server.npcs[0].body.pos();
        for _ in 0..18 {
            server.npcs[0].body.teleport(pin);
            server.tick();
        }
        let dx = server.npcs[0].body.pos()[0] - START[0];
        assert!(dx * side < -5.95, "side {side}, dx {dx}");
    }
}

#[test]
fn solo_companion_starts_clear_before_the_first_tick() {
    let (mut server, _client) = with_npc(false, [0.0; 2], &[]);
    for yaw in [-57.4_f32, 0.0, 90.0, 180.0] {
        let (sin, cos) = yaw.to_radians().sin_cos();
        server.companion_spacing = true;
        server.add_companion(0, [0.0; 3], yaw);
        let [x, y, _] = server
            .npcs
            .iter()
            .find(|n| n.owner == Some(0))
            .unwrap()
            .body
            .pos();
        assert!((x * cos + y * sin - 7.0).abs() < 0.001);
    }
}

#[test]
fn solo_companion_steps_to_the_side_even_at_the_follow_radius() {
    for yaw in [-57.4_f32, 0.0, 45.0, 90.0, 180.0] {
        let (sin, cos) = yaw.to_radians().sin_cos();
        for depth in [-8.0, -6.1, 0.0, 6.1, 8.0] {
            let (mut server, _client) = with_npc(false, [-depth * sin, depth * cos], &[]);
            server.companion_spacing = true;
            server.player_mut(0).unwrap().intent.yaw = yaw;
            let (end, _) = walk_of_npc(&mut server, [0.0; 2]);
            let lateral = end[0] * cos + end[1] * sin;
            assert!(
                lateral.abs() >= 5.95 && end[0].hypot(end[1]) < 9.0,
                "yaw {yaw}, depth {depth}, end {end:?}, lateral {lateral}"
            );
        }
    }
}

#[test]
fn the_companion_follows_over_steps() {
    // It stops 7 away from the player, so the hill has to be further off.
    let hill = HILL.map(|(id, [x, y, z], turn)| (id, [x + 8.0, y, z], turn));
    let (mut server, _client) = with_npc(false, [40.0, 0.0], &hill);
    let (end, highest) = walk_of_npc(&mut server, [0.0; 2]);
    assert!((39.0..42.0).contains(&highest), "{highest}");
    assert!(end[0] < 9.0 && end[2] < 1.0, "{end:?}");
}

#[test]
fn an_enemy_follows_over_steps() {
    let (mut server, _client) = with_npc(true, [32.0, 0.0], &HILL);
    let (end, highest) = walk_of_npc(&mut server, [0.0; 2]);
    assert!((39.0..42.0).contains(&highest), "{highest}");
    assert!(end[0] < 3.0 && end[2] < 1.0, "{end:?}");
}

#[test]
fn npcs_behind_a_wall_of_blocks_stay_on_the_ground_and_react() {
    let wall = [-8.0, 0.0, 8.0].map(|y| (item_id::TALL_BLOCK, [15.0, y, 0.0], 0));
    for is_enemy in [false, true] {
        for y in [0.0, 4.0, -7.0, 11.0] {
            let (mut server, _client) = with_npc(is_enemy, [25.0, y], &wall);
            let near = if is_enemy { 3.0 } else { 9.0 };
            // To the other side of the wall and back again.
            for (goal, has_to_arrive) in [
                ([0.0, 0.0], false),
                ([45.0, 0.0], true),
                ([0.0, 0.0], false),
                ([20.0, 40.0], true),
            ] {
                let (end, highest) = walk_of_npc(&mut server, goal);
                let distance = (end[0] - goal[0]).hypot(end[1] - goal[1]);
                assert!(
                    highest < 1.0,
                    "enemy {is_enemy}, {y}, to {goal:?}: {highest}"
                );
                assert!(
                    distance < near || !has_to_arrive,
                    "enemy {is_enemy}, {y}, to {goal:?}: {end:?}"
                );
            }
        }
    }
}

#[test]
fn npcs_find_a_way_around_a_pillar() {
    for is_enemy in [false, true] {
        for id in [item_id::PILLAR, item_id::TALL_BLOCK] {
            for beside in [0.0, 0.5, -1.5, 3.0] {
                for side in [[1.0, 0.0], [0.0, 1.0], [0.8, 0.6]] {
                    let at = |away: f32, beside: f32| {
                        [
                            side[0] * away - side[1] * beside,
                            side[1] * away + side[0] * beside,
                        ]
                    };
                    let [x, y] = at(15.0, beside);
                    let blocks = [(id, [x, y, 0.0], 0)];
                    let (mut server, _client) = with_npc(is_enemy, at(25.0, 0.0), &blocks);
                    let (end, highest) = walk_of_npc(&mut server, [0.0; 2]);
                    let near = if is_enemy { 3.0 } else { 9.0 };
                    assert!(
                        end[0].hypot(end[1]) < near && highest < 1.0,
                        "enemy {is_enemy}, {id} {beside} beside {side:?}: {end:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn npcs_find_a_way_around_a_wall_and_through_a_doorway() {
    let row = |middle| {
        let wall = |y| (id("yy_wall"), [15.0, y, 0.0], 1);
        [wall(-8.0), (id(middle), [15.0, 0.0, 0.0], 1), wall(8.0)]
    };
    for is_enemy in [false, true] {
        let near = if is_enemy { 3.0 } else { 9.0 };
        for y in [0.0, 1.0, -2.0, 3.0, -3.5] {
            let (mut server, _client) = with_npc(is_enemy, [25.0, y], &row("yy_doorway"));
            let (end, highest) = walk_of_npc(&mut server, [0.0; 2]);
            let distance = end[0].hypot(end[1]);
            assert!(
                distance < near && highest < 1.0,
                "enemy {is_enemy}, from {y}: {end:?}"
            );
        }
        for y in [0.0, 1.0, -3.0] {
            let alone = [(id("yy_wall"), [15.0, 0.0, 0.0], 1)];
            let (mut server, _client) = with_npc(is_enemy, [25.0, y], &alone);
            let (end, highest) = walk_of_npc(&mut server, [0.0; 2]);
            assert!(
                end[0].hypot(end[1]) < near && highest < 1.0,
                "enemy {is_enemy}, from {y}: {end:?}"
            );
        }
    }
}

#[test]
fn an_enemy_comes_in_through_the_door_only() {
    let house: Vec<_> = HOUSE
        .iter()
        .map(|&(slug, _, facing, at)| {
            let kind = catalog::structure(slug).unwrap().block();
            (id(slug), at, blocks::turn(kind, facing))
        })
        .collect();
    // They walk along walls, but do not think of a door on another side.
    for (from, arrives) in [
        ([-15.0, 6.0], true),
        ([-15.0, 1.0], true),
        ([-10.0, 15.0], true),
        ([6.0, -12.0], false),
        ([25.0, 6.0], false),
    ] {
        let (mut server, _client) = with_npc(true, from, &house);
        let (end, highest) = walk_of_npc(&mut server, [6.0, 6.0]);
        assert!(highest < 1.0, "from {from:?}: {end:?}");
        let is_inside = (0.0..12.0).contains(&end[0]) && (0.0..12.0).contains(&end[1]);
        assert_eq!(is_inside, arrives, "from {from:?}: {end:?}");
    }
}

#[test]
fn the_world_starts_anew_when_the_last_player_leaves() {
    let (mut server, connector) = start(config(), map_with_block());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    client.act(item_action::PICKUP, 7);
    server.tick();
    let changes = client.item_changes();
    assert!(changes.iter().any(|c| c.kind == item_change::PICKUP));

    client.0.close();
    server.tick();
    assert_eq!(server.player_count(), 0);
    let mut next = Client::join(&connector, "one", "");
    server.tick();
    let messages = next.messages();
    let ids = messages.iter().filter_map(|m| match m {
        ServerMessage::Joined(joined) => Some(joined.id),
        _ => None,
    });
    assert_eq!(ids.collect::<Vec<_>>(), [0], "the slot is free again");
    let lies = messages.iter().any(|m| {
        matches!(m, ServerMessage::ItemChange(c) if c.item_id == 7 && c.kind == item_change::DROP)
    });
    assert!(lies, "the block lies where the map has it");
}

#[test]
fn a_jump_counts_even_if_the_next_input_comes_in_the_same_tick() {
    let (mut server, connector) = start(config(), map());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    for (seq, flags) in [(1, move_flags::JUMP), (2, 0)] {
        let input = MoveInput::new([0.0; 3], 0.0, flags, seq);
        client.send(ClientMessage::Move(input));
    }
    let mut highest = 0.0_f32;
    let mut jumps = 0;
    for _ in 0..90 {
        server.tick();
        let body = &server.player(0).unwrap().body;
        highest = highest.max(body.pos()[2]);
        jumps += u32::from(server.player(0).unwrap().intent.jump);
    }
    assert!(highest > START[2] + 10.0, "{highest}");
    assert_eq!(jumps, 1);
}

#[test]
fn time_that_passes_becomes_ticks() {
    let (mut server, connector) = start(config(), map());
    let mut client = Client::join(&connector, "one", "");
    for _ in 0..60 {
        server.update(Duration::from_micros(16_667));
    }
    let tick = client.snapshot().tick;
    assert!((29..=30).contains(&tick), "{tick}");
    // A long pause is not caught up with.
    server.update(Duration::from_secs(5));
    assert!(client.snapshot().tick <= tick + 3);
}

/// A connection to C++ native clients, which leave when they get a larger message.
struct Narrow(MemoryServer);

impl ServerTransport for Narrow {
    fn poll(&mut self) -> Option<ServerEvent> {
        self.0.poll()
    }

    fn send(&mut self, slot: u16, message: Vec<u8>, delivery: Delivery) -> bool {
        assert!(message.len() <= self.message_limit(slot));
        self.0.send(slot, message, delivery)
    }

    fn close(&mut self, slot: u16, code: u16, reason: &str) {
        self.0.close(slot, code, reason);
    }

    fn release(&mut self, slot: u16) {
        self.0.release(slot);
    }

    fn message_limit(&self, _slot: u16) -> usize {
        2048
    }

    fn set_health(&mut self, health: Health) {
        self.0.set_health(health);
    }

    fn shutdown(&mut self) {
        self.0.shutdown();
    }
}

/// The sandbox map has 1000 and 2000.
#[test]
fn enemies_appear_whatever_the_map_says_of_their_return() {
    for (revive_min, revive_max) in [(1000, 2000), (30, 30), (-1, i32::MAX), (i32::MIN, 31)] {
        let mut map = map();
        map.enemy_generators.push(EnemyGenerator {
            pos: START,
            alive_max: 2,
            revive_min,
            revive_max,
            armor: 0,
            helmet: 0,
            shield: 0,
            sword: 0,
            crossbow: 0,
        });
        let (mut server, _) = start(config(), map);
        server.tick();
        assert_eq!(server.npcs.iter().filter(|npc| npc.is_enemy()).count(), 2);
    }
}

/// An enemy beside the start hits a player who has just come only after the time of protection,
/// or as soon as the player attacks; the same after each return.
#[test]
fn nobody_is_hurt_right_after_coming() {
    let hurt_after = |server: &mut Server| {
        (1..).find(|_| {
            server.tick();
            server.player(0).unwrap().body.hp < player::MAX_HP
        })
    };
    let begin = |protection: u32| {
        let mut map = map();
        map.enemy_generators.push(EnemyGenerator {
            pos: START,
            alive_max: 1,
            revive_min: 0,
            revive_max: 0,
            armor: 0,
            helmet: 0,
            shield: 0,
            sword: 1,
            crossbow: 0,
        });
        let (mut server, connector) = start(config(), map);
        server.protection = protection;
        let client = Client::join(&connector, "Ann", "adventurer");
        (server, client)
    };
    let (mut server, _client) = begin(0);
    let unprotected = hurt_after(&mut server).unwrap();
    assert!(unprotected < 60, "{unprotected}");

    let (mut server, _client) = begin(150);
    let first = hurt_after(&mut server).unwrap();
    assert!((150..210).contains(&first), "{first}");
    while server.player(0).unwrap().phase == Phase::Alive {
        server.tick();
    }
    while server.player(0).unwrap().phase != Phase::Alive {
        server.tick();
    }
    let again = hurt_after(&mut server).unwrap();
    assert!((149..210).contains(&again), "{again}");

    let (mut server, _client) = begin(150);
    server.tick();
    let look = &mut server.player_mut(0).unwrap().body.look;
    look.wear(Entry {
        slot: slot::WEAPON,
        item: item_id::SWORD,
        style: catalog::STYLE_DEFAULT,
        flags: ENTRY_EQUIPPED,
        instance: 0,
    });
    server.swing(0, None, Duration::from_secs(1));
    let attacker = hurt_after(&mut server).unwrap();
    assert!(attacker < 60, "{attacker}");
}

#[test]
fn a_native_client_hears_of_the_nearest_only() {
    let generator = |x: f32| EnemyGenerator {
        pos: [x, 20.0, 100.0],
        alive_max: 10,
        revive_min: 0,
        revive_max: 0,
        armor: 0,
        helmet: 0,
        shield: 0,
        sword: 0,
        crossbow: 0,
    };
    let map = MapData {
        enemy_generators: vec![generator(150.0), generator(60.0)],
        ..map()
    };
    let transport = MemoryServer::new(4);
    let connector = transport.connector();
    let transport = Box::new(Narrow(transport));
    let mut server = Server::new(config(), map, Arc::new(Flat(100)), transport, Rng::new(1));
    let mut client = Client::join(&connector, "one", "");
    for _ in 0..5 {
        server.tick();
        let snapshot = client.snapshot();
        let ids: Vec<u16> = snapshot
            .entities
            .iter()
            .filter(|e| e.state_flags & snapshot_state::REMOVE == 0)
            .map(|e| e.id)
            .collect();
        assert!(ids.contains(&0), "the player itself");
        assert!(ids.contains(&(NPC_ID_BASE + 20)), "the companion");
        let far = |id: &&u16| (NPC_ID_BASE..NPC_ID_BASE + 10).contains(*id);
        let near = |id: &&u16| (NPC_ID_BASE + 10..NPC_ID_BASE + 20).contains(*id);
        assert_eq!(ids.iter().filter(near).count(), 10);
        assert!(ids.iter().filter(far).count() < 10);
        client.send(ClientMessage::Ack(snapshot.seq));
    }
}

#[test]
fn shutting_down_tells_everybody() {
    let (mut server, connector) = start(config(), map());
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    server.shutdown();
    let reason = "server_shutdown".to_owned();
    let expected = ClientEvent::Closed(Closed::ByServer { code: 1001, reason });
    assert_eq!(client.events().last(), Some(&expected));
}

/// A server on level ground with a beetle some way off and a player.
fn with_beetle(distance: f32) -> (Server, Client, u16) {
    with_creature(430, distance)
}

fn with_creature(definition: u16, distance: f32) -> (Server, Client, u16) {
    let [x, y, z] = START;
    let map = MapData {
        items: vec![MapItem {
            definition,
            style: 0,
            pos: [x + distance, y, z],
            story_id: 7,
        }],
        ..map()
    };
    let (mut server, connector) = start(config(), map);
    let client = Client::join(&connector, "one", "");
    server.tick();
    let index = server.npcs.iter().position(|npc| npc.roaming.is_some());
    (server, client, NPC_ID_BASE + index.unwrap() as u16)
}

fn npc(server: &Server, id: u16) -> &super::npc::Npc {
    &server.npcs[usize::from(id - NPC_ID_BASE)]
}

#[test]
fn a_creature_roams_near_its_home_and_waits_for_riders() {
    let run = || {
        let (mut server, _client, id) = with_beetle(400.0);
        let home = npc(&server, id).body.pos();
        let mut farthest = 0.0f32;
        let mut turn = 0.0f32;
        let mut facing = npc(&server, id).body.actor.state.facing;
        for _ in 0..6000 {
            server.tick();
            let state = &npc(&server, id).body.actor.state;
            let away = (state.pos[0] - home[0]).hypot(state.pos[1] - home[1]);
            farthest = farthest.max(away);
            turn = turn.max(movement::turn_between(facing, state.facing).abs());
            facing = state.facing;
        }
        (farthest, turn, npc(&server, id).body.pos())
    };
    let (farthest, turn, end) = run();
    assert!((8.0..60.0).contains(&farthest), "{farthest}");
    assert!(turn <= 2.3, "it turns bit by bit: {turn}");
    assert_eq!(run().2, end, "it is the same every time");

    let (mut server, _client, id) = with_beetle(8.0);
    let before = npc(&server, id).body.pos();
    for _ in 0..300 {
        server.tick();
    }
    let after = npc(&server, id).body.pos();
    assert!((after[0] - before[0]).hypot(after[1] - before[1]) < 0.5);
}

#[test]
fn creatures_are_ridden_and_stay_where_they_are_left() {
    let (mut server, mut client, id) = with_beetle(1.0);
    client.messages();
    client.act(item_action::PICKUP, 7);
    server.tick();
    let look = client.look();
    assert!(look.is_some());
    let place = npc(&server, id).body.pos();
    let player = server.player(0).unwrap();
    assert_eq!(player.body.look.mount, 952);
    assert_eq!(player.body.mount, movement::Mount::Wolf);
    let on = player.body.pos();
    assert!((on[0] - place[0]).abs() < 0.5, "the rider is where it was");
    assert!(!npc(&server, id).is_active);
    assert_eq!(server.items[0].owner, Some(0));

    // It turns before it goes, and is faster than somebody on foot.
    let mut seq = 0;
    let mut run = |server: &mut Server, client: &mut Client, most_turn: f32| {
        let mut facing = server.player(0).unwrap().body.actor.state.facing;
        let mut speed = 0.0f32;
        for _ in 0..90 {
            seq += 1;
            let input = MoveInput::new([0.0, 1.0, 0.0], 0.0, 0, seq);
            client.send(ClientMessage::Move(input));
            server.tick();
            let state = &server.player(0).unwrap().body.actor.state;
            let turn = movement::turn_between(facing, state.facing).abs();
            assert!(turn <= most_turn, "{turn}");
            facing = state.facing;
            speed = state.vel[0].hypot(state.vel[1]);
        }
        speed
    };
    let riding = run(&mut server, &mut client, 9.2);
    let far = server.player(0).unwrap().body.pos();
    assert!((far[0] - on[0]).hypot(far[1] - on[1]) > 20.0);

    client.act(item_action::USE, 7);
    server.tick();
    assert_eq!(server.player(0).unwrap().body.look.mount, 0);
    let left = npc(&server, id);
    assert!(left.is_active);
    let (pos, me) = (left.body.pos(), server.player(0).unwrap().body.pos());
    let apart = (pos[0] - me[0]).hypot(pos[1] - me[1]);
    assert!(apart < 4.0, "the rider slides on for a moment: {apart}");
    assert_eq!(server.items[0].owner, Some(id));

    let walking = run(&mut server, &mut client, 360.0);
    assert!((walking - movement::FULL_SPEED).abs() < 0.1, "{walking}");
    assert!((riding / walking - 1.23).abs() < 0.05, "{riding}");
}

#[test]
fn riders_who_die_or_leave_let_their_creature_go() {
    for leaves in [false, true] {
        let (mut server, mut client, id) = with_beetle(1.0);
        client.act(item_action::PICKUP, 7);
        server.tick();
        assert!(!npc(&server, id).is_active);
        if leaves {
            server.release_items(0);
        } else {
            server.drop_everything(0);
        }
        assert!(npc(&server, id).is_active, "leaves: {leaves}");
        assert_eq!(server.items[0].owner, Some(id));
    }
}

#[test]
fn riders_change_from_a_creature_to_a_wolf_and_back() {
    let [x, y, z] = START;
    let item = |definition, aside, story_id| MapItem {
        definition,
        style: 0,
        pos: [x + aside, y, z],
        story_id,
    };
    let map = MapData {
        items: vec![item(430, 1.0, 7), item(item_id::WOLF, -1.0, 8)],
        ..map()
    };
    let (mut server, connector) = start(config(), map);
    let mut client = Client::join(&connector, "one", "");
    server.tick();
    let mut take = |id: u16| {
        // Nobody can take at once what they have just let go of.
        (0..super::items::REGRAB_TICKS).for_each(|_| server.tick());
        client.act(item_action::PICKUP, id);
        server.tick();
        let is_free = server
            .npcs
            .iter()
            .any(|npc| npc.roaming.is_some() && npc.is_active);
        (server.player(0).unwrap().body.look.mount, is_free)
    };
    assert_eq!(take(7), (952, false));
    assert_eq!(take(8), (mount_id::WOLF, true));
    assert_eq!(take(7), (952, false));
}

#[test]
fn nobody_hits_a_creature() {
    let (server, _client, id) = with_beetle(3.0);
    let npc = npc(&server, id);
    assert!(!npc.is_enemy() && npc.is_alive());
}

#[test]
fn creatures_live_only_where_they_are_settled() {
    let (server, _) = start(config(), map());
    assert!(server.npcs.iter().all(|npc| npc.roaming.is_none()));

    assert!(crate::creatures::of_map("sandbox_20x20").is_empty());
    let (mut server, connector) = start(config(), map());
    server.settle(crate::creatures::of_map("original_game_map_y8"));
    let places = |server: &Server| -> Vec<_> {
        let tame = server.npcs.iter().filter(|npc| npc.roaming.is_some());
        tame.map(|npc| npc.body.pos()).collect()
    };
    let before = places(&server);
    assert_eq!(before.len(), 4);
    let apart = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let tame = server.npcs.iter().filter(|npc| npc.roaming.is_some());
    let mut wild = 0;
    for (i, (npc, &a)) in tame.zip(&before).enumerate() {
        assert!(
            before[..i].iter().all(|&b| apart(a, b) >= 16.0),
            "{before:?}"
        );
        // Nobody who starts is hunted at once.
        let sight = npc.hunting.as_ref().map(|hunting| hunting.wild.sight);
        wild += usize::from(sight.is_some());
        assert!(apart(a, START) >= sight.unwrap_or(20.0), "{before:?}");
    }
    assert_eq!(wild, 1);

    let client = Client::join(&connector, "one", "");
    server.tick();
    drop(client);
    for _ in 0..5 {
        server.tick();
    }
    assert_eq!(places(&server).len(), 4, "also after the world starts anew");
}

const WILD_SPIDER: u16 = 433;

#[test]
fn a_wild_creature_hunts_players_on_foot() {
    let (mut server, _client, id) = with_creature(WILD_SPIDER, 30.0);
    let hp = |server: &Server| server.player(0).unwrap().body.hp;
    let mut bites = Vec::new();
    let mut before = hp(&server);
    let mut fastest = 0.0f32;
    server.player_mut(0).unwrap().safe_until = 0;
    for _ in 0..300 {
        server.tick();
        let vel = npc(&server, id).body.actor.state.vel;
        fastest = fastest.max(vel[0].hypot(vel[1]));
        let now = hp(&server);
        if now != before {
            assert_eq!(before - now, 8);
            bites.push(server.tick);
            // Whoever is hit stays, as if they walked back.
            server.player_mut(0).unwrap().body.actor.state.impulse = [0.0; 2];
        }
        before = now;
    }
    let pace = movement::FULL_SPEED * 0.346;
    assert!((fastest - pace).abs() < 0.3, "{fastest} {pace}");
    assert!(bites.len() > 4, "{bites:?}");
    // 0.9 s from one to the next, as in Y92.
    let apart = |pair: &[u32]| (26..=29).contains(&(pair[1] - pair[0]));
    assert!(bites.windows(2).all(apart), "{bites:?}");
    assert!(npc(&server, id).is_enemy());
}

#[test]
fn a_wild_creature_leaves_riders_and_those_far_away_alone() {
    for (distance, mount) in [(30.0, movement::Mount::Wolf), (60.0, movement::Mount::None)] {
        let (mut server, _client, id) = with_creature(WILD_SPIDER, distance);
        let player = server.player_mut(0).unwrap();
        player.safe_until = 0;
        player.body.mount = mount;
        let before = npc(&server, id).body.pos();
        (0..200).for_each(|_| server.tick());
        let after = npc(&server, id).body.pos();
        assert!((after[0] - before[0]).abs() < 0.5, "{distance}");
    }
}

#[test]
fn whoever_beats_a_wild_creature_can_ride_it() {
    let (mut server, mut client, id) = with_creature(WILD_SPIDER, 2.0);
    let looks = |server: &Server| {
        let npc = npc(server, id);
        let look = &npc.body.look;
        (look.skin, look.profile, npc.body.hp, npc.max_hp())
    };
    let mount = |server: &Server| server.player(0).unwrap().body.look.mount;
    assert_eq!(looks(&server), (114, 214, 10, 10));
    client.act(item_action::PICKUP, 7);
    server.tick();
    assert_eq!(mount(&server), 0, "nobody mounts a wild one");

    // It is beaten in the tick in which it bites.
    server.player_mut(0).unwrap().safe_until = 0;
    while server.swings.is_empty() {
        assert!(server.tick < 200);
        server.think();
        server.tick += 1;
    }
    let body = &server.player(0).unwrap().body;
    let (pos, hp) = (body.pos(), body.hp);
    server.damage(0, pos, id, 2.0);
    server.resolve_swings();
    assert_eq!(server.player(0).unwrap().body.hp, hp);
    assert_eq!(looks(&server), (113, 213, 50, 50));
    let beaten = npc(&server, id);
    assert!(beaten.is_alive() && !beaten.is_enemy(), "it does not die");
    (0..100).for_each(|_| server.tick());
    assert_eq!(
        server.player(0).unwrap().body.hp,
        hp,
        "it bites nobody any more"
    );

    client.act(item_action::PICKUP, 7);
    server.tick();
    assert_eq!(mount(&server), 955);
    client.act(item_action::USE, 7);
    server.tick();
    assert_eq!(mount(&server), 0);
    let free = server.npcs.iter().find(|npc| npc.is_active).unwrap();
    assert!(
        free.hunting.is_none() && free.body.look.skin == 113,
        "it stays tame"
    );
}

/// Its bite reaches farther than a sword reaches a person.
#[test]
fn whoever_stands_still_can_hit_the_creature_that_bites() {
    let (mut server, mut client, id) = with_creature(WILD_SPIDER, 12.0);
    let player = server.player_mut(0).unwrap();
    let sword = catalog::item(item_id::SWORD).unwrap();
    player.body.look.wear(Entry::worn(sword));
    player.safe_until = 0;
    while server.player(0).unwrap().body.hp == player::MAX_HP {
        assert!(server.tick < 300, "it does not bite");
        server.tick();
    }
    let player = server.player_mut(0).unwrap();
    // As if they had walked back.
    player.body.teleport(START);
    player.body.actor.state.impulse = [0.0; 2];
    client.send(ClientMessage::Swing {
        target: 0,
        debug: false,
    });
    server.tick();
    server.tick();
    assert!(!npc(&server, id).is_enemy(), "the sword does not reach it");
}

#[test]
fn arrows_beat_a_wild_creature_as_well() {
    let (mut server, mut client, id) = with_creature(WILD_SPIDER, 30.0);
    let crossbow = catalog::item(item_id::CROSSBOW).unwrap();
    let player = server.player_mut(0).unwrap();
    player.body.look.wear(Entry::worn(crossbow));
    player.safe_until = u32::MAX;
    let mut has_flown = false;
    while npc(&server, id).is_enemy() {
        assert!(server.tick < 600, "it lives");
        let place = [START[0] + 8.0, START[1], START[2]];
        server.npcs[usize::from(id - NPC_ID_BASE)]
            .body
            .teleport(place);
        if server.tick % 30 == 0 {
            server.player_mut(0).unwrap().last_swing_at = None;
            client.send(ClientMessage::Swing {
                target: 0,
                debug: false,
            });
        }
        server.tick();
        has_flown |= !server.projectiles.is_empty();
    }
    assert!(has_flown);
    let hp = npc(&server, id).body.hp;
    assert_eq!(hp, 50);
    // An arrow that was still on its way hurts it no more.
    server.damage(0, START, id, 8.0);
    assert_eq!(npc(&server, id).body.hp, hp);
}

#[test]
fn a_beaten_creature_is_wild_again_when_the_world_starts_anew() {
    let (mut server, client, id) = with_creature(WILD_SPIDER, 60.0);
    let [x, y, _] = npc(&server, id).body.pos();
    server.damage(0, START, id, 2.0);
    server.damage(0, START, id, 2.0);
    assert!(!npc(&server, id).is_enemy());
    drop(client);
    server.tick();
    let again = npc(&server, id);
    assert!(again.is_enemy() && again.hunting.is_some());
    assert_eq!((again.body.hp, again.body.look.skin), (10, 114));
    assert_eq!(again.body.pos()[..2], [x, y]);
}

#[test]
fn whoever_a_wild_creature_kills_gets_time_to_leave() {
    let (mut server, _client, id) = with_creature(WILD_SPIDER, 6.0);
    // 5 seconds, as in the program.
    server.protection = 150;
    server.player_mut(0).unwrap().safe_until = 0;
    let is_alive = |server: &Server| server.player(0).unwrap().phase == Phase::Alive;
    while is_alive(&server) {
        assert!(server.tick < 900, "nobody dies");
        server.tick();
    }
    assert!(npc(&server, id).is_enemy());
    while !is_alive(&server) {
        assert!(server.tick < 1800, "nobody comes back");
        server.tick();
    }
    for _ in 0..145 {
        server.tick();
        assert_eq!(server.player(0).unwrap().body.hp, player::MAX_HP);
    }
}

#[test]
fn a_silver_spider_waits_for_a_rider() {
    let (mut server, _client, id) = with_creature(432, 200.0);
    let before = npc(&server, id).body.pos();
    (0..600).for_each(|_| server.tick());
    let after = npc(&server, id);
    assert!((after.body.pos()[0] - before[0]).abs() < 0.5 && !after.is_enemy());
}

#[test]
fn creatures_are_as_fast_as_they_say() {
    for creature in crate::creatures::CREATURES.iter() {
        let wild = creature.wild.as_ref().map(|wild| wild.gait);
        for gait in [Some(creature.ridden), creature.roaming, wild]
            .into_iter()
            .flatten()
        {
            let world = movement::StepWorld {
                map: &Flat(100),
                blocks: &[],
                sphere: None,
                water: 55.0,
                time_us: 0,
            };
            let input = movement::MoveInput {
                force: [1.0, 0.0, 0.0],
                ..movement::MoveInput::default()
            };
            let mut actor = movement::Actor::standing(START);
            for _ in 0..200 {
                actor.step_creature(&input, gait, movement::Mount::Wolf, &world);
            }
            let pace = actor.state.vel[0] / movement::FULL_SPEED;
            assert!(
                (pace - gait.pace).abs() < 0.02,
                "{}: {pace} {gait:?}",
                creature.name
            );
        }
    }
}
