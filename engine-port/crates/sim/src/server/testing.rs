//! Plays the scenes of `scripts/cp437_reference/record_server.cpp` and compares every message with
//! what the C++ server sent, byte by byte.
//!
//! Only right where the scenes were recorded, on Windows with the GNU toolchain: others round sines
//! and angles differently, and in a fight the smallest difference soon leads to another outcome.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::player::LookOrigin;
use super::{Rng, Server, ServerConfig};
use crate::catalog::profile_id;
use crate::map_data::{EnemyGenerator, MapData, MapItem, PlayerStart};
use crate::movement::{Area, Soup, Surroundings, TerrainPatch};
use crate::protocol::{Contract, ServerMessage, SnapshotEntity};
use crate::transport::{Delivery, Health, ServerEvent, ServerTransport};

#[derive(Default)]
struct Wire {
    events: VecDeque<ServerEvent>,
    sent: Vec<(u16, Vec<u8>)>,
}

#[derive(Clone, Default)]
struct TestTransport(Arc<Mutex<Wire>>);

impl ServerTransport for TestTransport {
    fn poll(&mut self) -> Option<ServerEvent> {
        self.0.lock().unwrap().events.pop_front()
    }

    fn send(&mut self, slot: u16, message: Vec<u8>, _: Delivery) -> bool {
        self.0.lock().unwrap().sent.push((slot, message));
        true
    }

    fn close(&mut self, _: u16, _: u16, _: &str) {}
    fn release(&mut self, _: u16) {}

    fn message_limit(&self, _: u16) -> usize {
        65_535
    }

    fn set_health(&mut self, _: Health) {}
    fn shutdown(&mut self) {}
}

/// The level ground of the recorder, with its patches in the order of the C++ quadtree. The order
/// matters where a character touches two of them at once.
struct Ground(u16);

impl Ground {
    /// The ground reaches this many patches to all sides.
    const PATCHES: i32 = 40;

    fn height_at(&self, at: [f64; 2]) -> Option<f32> {
        let edge = f64::from(Self::PATCHES * 8);
        at.iter()
            .all(|v| (-edge..edge).contains(v))
            .then_some(self.0.into())
    }

    /// Where the tree begins after it grew with the patches as the recorder adds them.
    const TREE_CORNER: [i32; 2] = [-40, -83];

    fn place_in_tree(patch: [i32; 2]) -> i32 {
        let [x, y] = [0, 1].map(|i| patch[i] - Self::TREE_CORNER[i]);
        (0..7)
            .map(|bit| (x >> bit & 1 | (y >> bit & 1) << 1) << (2 * bit))
            .sum()
    }
}

impl Surroundings for Ground {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |i: usize| {
            let patch = |at: f64| (at / 8.0).floor() as i32;
            let first = patch(area.center[i] - area.reach[i]).max(-Self::PATCHES);
            first..=patch(area.center[i] + area.reach[i]).min(Self::PATCHES - 1)
        };
        let mut patches: Vec<[i32; 2]> = range(1)
            .flat_map(|y| range(0).map(move |x| [x, y]))
            .collect();
        patches.sort_by_key(|&patch| Self::place_in_tree(patch));
        for patch in patches {
            soup.add_patch(&TerrainPatch {
                corner: patch.map(|at| at * 8),
                heights: &[[self.0; 5]; 5],
                visual: &[[0; 8]; 8],
                diag: 0,
            });
        }
    }

    fn terrain_height(&self, x: f32, y: f32) -> Option<f32> {
        self.height_at([x.into(), y.into()])
    }

    fn ground_below(&self, x: f64, y: f64) -> Option<f32> {
        self.height_at([x, y])
    }
}

/// One entry of a recording.
struct Entry<'a> {
    kind: u8,
    slot: u16,
    data: &'a [u8],
}

fn entries(mut bytes: &[u8]) -> impl Iterator<Item = Entry<'_>> {
    std::iter::from_fn(move || {
        let (&[kind, slot, low, high], rest) = bytes.split_first_chunk::<4>()?;
        let (data, rest) = rest.split_at(usize::from(u16::from_le_bytes([low, high])));
        bytes = rest;
        Some(Entry {
            kind,
            slot: slot.into(),
            data,
        })
    })
}

fn f32_at(data: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn i32_at(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn floats<const N: usize>(data: &[u8], at: usize) -> [f32; N] {
    std::array::from_fn(|i| f32_at(data, at + 4 * i))
}

fn is_same(expected: &[u8], actual: &[u8]) -> bool {
    if expected.len() != actual.len() || expected[0] != actual[0] {
        return false;
    }
    let (mut expected, mut actual) = (expected.to_vec(), actual.to_vec());
    if matches!(expected[0], b'b' | b'q') {
        // A placed block is a mesh as well in C++, which comes first.
        for entity in (12..expected.len()).step_by(140) {
            let support = entity + 84..entity + 87;
            if expected[support.clone()] == [0, 0, 2] && actual[support.end - 1] == 3 {
                actual[support].copy_from_slice(&[0, 0, 2]);
            }
        }
    }
    if expected[0] == b'a' {
        // C++ counts some changes several times.
        expected[4..8].fill(0);
        actual[4..8].fill(0);
    }
    expected == actual
}

/// Both messages, or the entities of two snapshots that differ.
fn differences(expected: Option<&&[u8]>, actual: Option<&&[u8]>) -> String {
    let decode = |m: Option<&&[u8]>| m.map(|m| ServerMessage::decode(m).unwrap());
    match (decode(expected), decode(actual)) {
        (Some(ServerMessage::Snapshot(a)), Some(ServerMessage::Snapshot(b)))
            if a.entities.len() == b.entities.len() && a.full == b.full =>
        {
            let entities = a.entities.iter().zip(&b.entities);
            let different = entities.filter(|(a, b)| !is_same_entity(a, b));
            different
                .map(|(a, b)| format!("C++  {a:?}\nport {b:?}\n"))
                .collect()
        }
        (a, b) => format!("C++  {a:?}\nport {b:?}"),
    }
}

fn is_same_entity(a: &SnapshotEntity, b: &SnapshotEntity) -> bool {
    let encode = |entity: &SnapshotEntity| {
        let entities = vec![*entity];
        ServerMessage::Snapshot(Contract::numabe().snapshot(true, 0, 0, entities)).encode()
    };
    is_same(&encode(a), &encode(b))
}

/// Scene, tick and player where C++ throws somebody up who steps onto a block, with more speed than
/// a jump has. The port does not.
const LAUNCHES: &[(&str, u32, u16)] = &[("blocks", 55, 0), ("blocks", 59, 1), ("blocks", 99, 0)];

/// Takes over what C++ made of the launch, so that all that follows can be compared. Whatever else
/// there is in the message has to be the same.
fn accept_launch(server: &mut Server, id: u16, expected: &[u8], actual: &[u8]) -> bool {
    let decode = |message| match ServerMessage::decode(message) {
        Ok(ServerMessage::Snapshot(snapshot)) => Some(snapshot),
        _ => None,
    };
    let (Some(expected), Some(mut actual)) = (decode(expected), decode(actual)) else {
        return false;
    };
    let theirs = expected.entities.iter().find(|entity| entity.id == id);
    let ours = actual.entities.iter_mut().find(|entity| entity.id == id);
    let (Some(theirs), Some(ours)) = (theirs, ours) else {
        return false;
    };
    if theirs.vel[2] <= ours.vel[2] {
        return false;
    }
    *ours = SnapshotEntity {
        pos: theirs.pos,
        vel: theirs.vel,
        slope: theirs.slope,
        accum_contact: theirs.accum_contact,
        support_z: theirs.support_z,
        support_item: theirs.support_item,
        support_source: theirs.support_source,
        support_valid: theirs.support_valid,
        ..*ours
    };
    let state = &mut server.player_mut(id).unwrap().body.actor.state;
    state.pos = theirs.pos;
    state.vel = theirs.vel;
    state.slope = theirs.slope;
    state.contact = theirs.accum_contact;
    // Companions have already looked where the player is.
    server.think();
    expected == actual
}

/// Panics at the first difference. The scene takes place on `land`, or on level ground.
pub fn replay(name: &str, scene: &[u8], land: Option<Arc<dyn Surroundings>>) {
    let wire = TestTransport::default();
    let mut map = MapData::default();
    let mut height = 0;
    let mut server = None;
    let mut expected: Vec<(u16, &[u8])> = Vec::new();
    let mut compared = 0;
    let mut launches = BTreeSet::new();
    let mut check = |server: &mut Option<Server>,
                     tick: u32,
                     expected: &mut Vec<(u16, &[u8])>,
                     compared: &mut usize| {
        let sent = std::mem::take(&mut wire.0.lock().unwrap().sent);
        for slot in 0..50 {
            let theirs = expected.iter().filter(|(to, _)| *to == slot);
            // The recorder leaves out the answers to a join.
            let ours = sent
                .iter()
                .filter(|(to, message)| *to == slot && !matches!(message[0], b'n' | b'g'));
            let theirs: Vec<&[u8]> = theirs.map(|(_, message)| *message).collect();
            let ours: Vec<&[u8]> = ours.map(|(_, message)| message.as_slice()).collect();
            for index in 0..theirs.len().max(ours.len()) {
                let (a, b) = (theirs.get(index), ours.get(index));
                let mut accept = |a, b| {
                    let mut here = LAUNCHES.iter().filter(|l| (l.0, l.1) == (name, tick));
                    here.any(|l| {
                        let is_launch = accept_launch(server.as_mut().unwrap(), l.2, a, b);
                        launches.extend(is_launch.then_some((tick, l.2)));
                        is_launch
                    })
                };
                if !a.zip(b).is_some_and(|(a, b)| is_same(a, b) || accept(a, b)) {
                    let differences = differences(a, b);
                    panic!("{name}, tick {tick}, player {slot}, message {index}:\n{differences}");
                }
                *compared += 1;
            }
        }
        expected.clear();
    };

    let mut tick = 0;
    for Entry { kind, slot, data } in entries(scene) {
        let event = |event| wire.0.lock().unwrap().events.push_back(event);
        match kind {
            b'H' => height = f32_at(data, 0) as u16,
            b'I' => map.items.push(MapItem {
                definition: u16_at(data, 0),
                style: u16_at(data, 2),
                pos: floats(data, 4),
                story_id: i32_at(data, 16),
            }),
            b'G' => {
                let number = |index: usize| i32_at(data, 12 + 4 * index);
                map.enemy_generators.push(EnemyGenerator {
                    pos: floats(data, 0),
                    alive_max: number(0),
                    revive_min: number(1),
                    revive_max: number(2),
                    armor: number(3),
                    helmet: number(4),
                    shield: number(5),
                    sword: number(6),
                    crossbow: number(7),
                });
            }
            b'P' => {
                let [x, y, z, yaw, dir] = floats(data, 0);
                let pos = [x, y, z];
                map.player_start = Some(PlayerStart { pos, yaw, dir });
            }
            b'Z' => {
                let config = ServerConfig {
                    max_players: 50,
                    contract: Contract::numabe(),
                    sphere: None,
                    fly: false,
                };
                server = Some(Server::new(
                    config,
                    std::mem::take(&mut map),
                    land.clone().unwrap_or_else(|| Arc::new(Ground(height))),
                    Box::new(wire.clone()),
                    Rng::new(i32_at(data, 0) as u32),
                ));
            }
            b'C' => event(ServerEvent::Connected { slot }),
            b'D' => event(ServerEvent::Disconnected { slot }),
            b'M' => {
                let started = server.as_ref().unwrap().started;
                let stamp = u64::from_le_bytes(data[..8].try_into().unwrap());
                event(ServerEvent::Message {
                    slot,
                    bytes: data[8..].to_vec(),
                    received: started + Duration::from_micros(stamp),
                });
            }
            b'A' => {
                let player = server.as_mut().unwrap().player_mut(slot).unwrap();
                let body = &mut player.body;
                body.dress(profile_id::ADVENTURER, LookOrigin::Scene(None));
            }
            b'O' => expected.push((slot, data)),
            b'T' => {
                check(&mut server, tick, &mut expected, &mut compared);
                tick = i32_at(data, 0) as u32;
                let server = server.as_mut().unwrap();
                server.tick();
                assert_eq!(server.tick, tick);
            }
            _ => panic!("unknown entry {kind}"),
        }
    }
    check(&mut server, tick, &mut expected, &mut compared);
    assert!(compared > 0);
    let expected = LAUNCHES.iter().filter(|launch| launch.0 == name);
    let expected = expected.map(|&(_, tick, player)| (tick, player)).collect();
    assert_eq!(launches, expected);
}
