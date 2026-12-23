//! Plays the scenes of `scripts/cp437_reference/record_server.cpp` and compares every message with
//! what the C++ server sent.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::player::LookOrigin;
use super::{Rng, Server, ServerConfig};
use crate::catalog::profile_id;
use crate::map_data::{EnemyGenerator, MapData, MapItem, PlayerStart};
use crate::movement::{Area, Soup, Surroundings, TerrainPatch};
use crate::protocol::{Contract, ServerMessage, SnapshotEntity};
use crate::transport::{Delivery, Health, ServerEvent, ServerTransport};

/// Largest difference of a position, speed or angle, from the order of additions in the physics.
const TOLERANCE: f32 = 0.01;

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
    /// Where the tree begins after it grew with the patches as the recorder adds them.
    const TREE_CORNER: [i32; 2] = [-40, -83];

    fn place_in_tree(patch: [i32; 2]) -> i32 {
        let [x, y] = [0, 1].map(|i| patch[i] - Self::TREE_CORNER[i]);
        (0..7).map(|bit| (x >> bit & 1 | (y >> bit & 1) << 1) << (2 * bit)).sum()
    }
}

impl Surroundings for Ground {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |i: usize| {
            let patch = |at: f64| (at / 8.0).floor() as i32;
            patch(area.center[i] - area.reach[i])..=patch(area.center[i] + area.reach[i])
        };
        let mut patches: Vec<[i32; 2]> = range(1).flat_map(|y| range(0).map(move |x| [x, y])).collect();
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

    fn terrain_height(&self, _: f32, _: f32) -> Option<f32> {
        Some(self.0.into())
    }

    fn ground_below(&self, _: f64, _: f64) -> Option<f32> {
        Some(self.0.into())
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

/// Where a message has numbers that may differ a little: first those of places and speeds, then
/// those of angles.
fn inexact_fields(message: &[u8]) -> (Vec<usize>, Vec<usize>) {
    match message[0] {
        b'j' => (vec![5, 9, 13], vec![17]),
        b'i' => (vec![22, 26, 30], vec![]),
        b'v' => (vec![12, 16, 20], vec![]),
        b'h' => (vec![7, 11, 15, 23, 27, 31], vec![19]),
        b'r' => (vec![4, 8, 12], vec![]),
        b'b' | b'q' => {
            let entities = || (12..message.len()).step_by(140);
            let places = [10, 14, 18, 40, 44, 48, 60, 64, 68, 72, 76, 80];
            let all = |fields: &'static [usize]| {
                entities().flat_map(|at| fields.iter().map(move |field| at + field))
            };
            (places.iter().flat_map(|f| entities().map(move |at| at + f)).collect(), all(&[22, 52]).collect())
        }
        _ => (vec![], vec![]),
    }
}

fn is_same(expected: &[u8], actual: &[u8]) -> bool {
    if expected.len() != actual.len() || expected[0] != actual[0] {
        return false;
    }
    let (mut expected, mut actual) = (expected.to_vec(), actual.to_vec());
    let (places, angles) = inexact_fields(&expected);
    for (at, is_angle) in places
        .into_iter()
        .map(|at| (at, false))
        .chain(angles.into_iter().map(|at| (at, true)))
    {
        let mut difference = (f32_at(&expected, at) - f32_at(&actual, at)).abs();
        if is_angle {
            // Angles that C++ does not bring into the range of a circle.
            difference = difference.min((difference % 360.0 - 360.0).abs()).min(difference % 360.0);
        }
        if difference > TOLERANCE {
            return false;
        }
        expected[at..at + 4].fill(0);
        actual[at..at + 4].fill(0);
    }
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
            let different = entities.filter(|(a, b)| !is_near(a, b));
            different
                .map(|(a, b)| format!("C++  {a:?}\nport {b:?}\n"))
                .collect()
        }
        (a, b) => format!("C++  {a:?}\nport {b:?}"),
    }
}

fn is_near(a: &SnapshotEntity, b: &SnapshotEntity) -> bool {
    let encode = |entity: &SnapshotEntity| {
        let entities = vec![*entity];
        ServerMessage::Snapshot(Contract::numabe().snapshot(true, 0, 0, entities)).encode()
    };
    is_same(&encode(a), &encode(b))
}

fn replay(name: &str) {
    let path = format!("{}/tests/golden/server/{name}.scene.gz", env!("CARGO_MANIFEST_DIR"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();

    let wire = TestTransport::default();
    let mut map = MapData::default();
    let mut height = 0;
    let mut server = None;
    let mut expected: Vec<(u16, &[u8])> = Vec::new();
    let mut compared = 0;
    let check = |tick: u32, expected: &mut Vec<(u16, &[u8])>, compared: &mut usize| {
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
                if !a.zip(b).is_some_and(|(a, b)| is_same(a, b)) {
                    let differences = differences(a, b);
                    panic!("{name}, tick {tick}, player {slot}, message {index}:\n{differences}");
                }
                *compared += 1;
            }
        }
        expected.clear();
    };

    let mut tick = 0;
    for Entry { kind, slot, data } in entries(&bytes) {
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
                    Arc::new(Ground(height)),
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
                check(tick, &mut expected, &mut compared);
                tick = i32_at(data, 0) as u32;
                let server = server.as_mut().unwrap();
                server.tick();
                assert_eq!(server.tick, tick);
            }
            _ => panic!("unknown entry {kind}"),
        }
    }
    check(tick, &mut expected, &mut compared);
    assert!(compared > 0);
}

#[test]
fn session() {
    replay("session");
}

#[test]
fn fight() {
    replay("fight");
}

#[test]
fn crossbow() {
    replay("crossbow");
}

#[test]
fn mounts() {
    replay("mounts");
}

#[test]
fn blocks() {
    replay("blocks");
}

#[test]
fn limits() {
    replay("limits");
}

#[test]
fn anything() {
    replay("anything_1");
    replay("anything_2");
}
