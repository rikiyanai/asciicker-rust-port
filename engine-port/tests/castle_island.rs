//! Players can walk into the buildings of the map CASTLE ISLAND. It is only there once
//! `scripts/import_y92_maps.py` has fetched it.

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::FRAC_PI_4;

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_sim::movement::{Mount, MoveInput, MoveState, StepWorld, step};
use asciicker_sim::server::PICKUP_RADIUS;

const MAP: &str = "assets/a3d/castle_island.a3d";
/// How far around the start somebody looks for a way.
const REACH: f32 = 25.0;

struct Land {
    map: MapSurroundings,
    water: f32,
}

impl Land {
    fn walk(&self, from: &MoveState, angle: f32, steps: u64, jump: bool) -> MoveState {
        let mut state = from.clone();
        for i in 1..=steps {
            let input = MoveInput {
                force: [angle.cos(), angle.sin(), 0.0],
                jump: jump && i == 1,
                ..MoveInput::default()
            };
            let around = StepWorld {
                map: &self.map,
                blocks: &[],
                sphere: None,
                water: self.water,
                time_us: i * 15_000,
            };
            state = step(&state, &input, Mount::None, &around).0;
        }
        state
    }

    /// The heights by place of where somebody gets on foot, without a jump, until they reach the
    /// goal. Those nearest to it look for a way first.
    fn explore(&self, start: [f32; 3], goal: [f32; 2]) -> HashMap<[i32; 2], Vec<f32>> {
        let mut places: HashMap<[i32; 2], Vec<f32>> = HashMap::new();
        let mut open: BTreeMap<_, Vec<_>> = BTreeMap::new();
        open.insert(0, vec![MoveState::standing(start)]);
        while let Some(mut nearest) = open.first_entry() {
            let Some(from) = nearest.get_mut().pop() else {
                nearest.remove();
                continue;
            };
            for way in 0..8u8 {
                let end = self.walk(&from, f32::from(way) * FRAC_PI_4, 5, false);
                let [x, y, z] = end.pos;
                if (x - start[0]).abs().max((y - start[1]).abs()) > REACH {
                    continue;
                }
                let heights = places.entry([x, y].map(|v| v.floor() as i32)).or_default();
                if heights.iter().all(|h| (h - z).abs() > 24.0) {
                    heights.push(z);
                    let distance = (x - goal[0]).hypot(y - goal[1]);
                    if distance < 1.0 {
                        return places;
                    }
                    let end = MoveState {
                        vel: [0.0; 3],
                        ..end
                    };
                    open.entry(distance as i32).or_default().push(end);
                }
            }
        }
        places
    }
}

/// Every place with its height in world units, north at the top.
fn draw(places: &HashMap<[i32; 2], Vec<f32>>, start: [f32; 3]) {
    let [x, y] = [start[0], start[1]].map(|v| v as i32);
    let reach = REACH as i32;
    for row in (y - reach..=y + reach).rev() {
        let cells = (x - reach..=x + reach).map(|col| {
            let heights = places.get(&[col, row]);
            let highest = heights.map(|h| h.iter().copied().fold(f32::MIN, f32::max) / 16.0);
            highest.map_or(" .".to_string(), |h| format!("{:2}", h as i32 % 100))
        });
        println!("{row:4} {}", cells.collect::<String>());
    }
}

/// The map, if it is installed.
fn load() -> Option<Land> {
    if !std::path::Path::new(MAP).is_file() {
        println!("{MAP} is not installed");
        return None;
    }
    let choice = MapChoice {
        map: Some(MAP.to_string()),
        ..MapChoice::default()
    };
    let loaded = load_map(&choice, &Progress::default()).expect("map");
    Some(Land {
        map: MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes),
        water: loaded.map.water,
    })
}

/// Whether somebody gets from a place, x, y and height, to another one.
fn check(start: [f32; 3], goal: [f32; 2]) {
    let Some(land) = load() else { return };
    let start = [start[0], start[1], start[2] * 16.0];
    let places = land.explore(start, goal);
    draw(&places, start);
    let is_there = |place: &[i32; 2]| {
        let [dx, dy] = [0, 1].map(|i| place[i] as f32 + 0.5 - goal[i]);
        dx.hypot(dy) < 2.0
    };
    assert!(places.keys().any(is_there), "nobody gets in");
}

/// The way around a corner may be longer than people look for, so doors are open for everybody
/// who goes straight ahead, not only in their middle. The ledges in front of church and cathedral
/// are a bit too high for a step where the ground is low, and take a jump there.
#[test]
fn doors_are_open_straight_ahead() {
    let Some(land) = load() else { return };
    let north = 2.0 * FRAC_PI_4;
    // Where somebody starts, the direction, and how far they have to get.
    let doors = [
        ([-73.0, 285.0, 25.0], north, 300.0),
        ([7.0, 436.0, 28.0], north, 446.0),
        ([-233.0, 550.0, 54.0], north, 566.0),
        ([-14.0, 224.0, 22.7], -north, 210.0),
    ];
    for ([x, y, z], angle, goal) in doors {
        for beside in [-0.8, -0.4, 0.0, 0.4, 0.8] {
            let start = MoveState::standing([x + beside, y, z * 16.0]);
            let is_inside = |state: &MoveState| (state.pos[1] - goal) * angle.sin() > 0.0;
            let mut end = land.walk(&start, angle, 100, false);
            if !is_inside(&end) {
                end = land.walk(&end, angle, 100, true);
            }
            println!("from {:?} to {:?}", start.pos, end.pos);
            assert!(is_inside(&end), "stopped at {:?}", end.pos);
        }
    }
}

#[test]
fn players_can_walk_into_the_church() {
    check([-73.0, 285.0, 25.0], [-73.0, 305.0]);
}

#[test]
fn players_can_walk_into_the_cathedral() {
    check([7.0, 436.0, 28.0], [7.0, 455.0]);
}

#[test]
fn players_can_walk_into_the_castle() {
    check([-233.0, 550.0, 54.0], [-233.0, 566.0]);
}

#[test]
fn players_can_walk_into_the_tower_of_the_castle() {
    check([-224.0, 552.0, 54.0], [-218.0, 555.0]);
}

/// The gallery above the gate is too low for somebody on the lower end of the ramps, so the way
/// up begins beside it.
#[test]
fn a_jump_leads_onto_the_ramps_of_the_castle() {
    let Some(land) = load() else { return };
    let north = 2.0 * FRAC_PI_4;
    for (side, x) in [(-1.0, -243.5), (1.0, -222.5)] {
        let beside = MoveState::standing([-233.0 + side * 7.0, 562.0, 864.0]);
        let out = if side > 0.0 { 0.0 } else { 2.0 * north };
        let on_ramp = land.walk(&beside, out, 60, true);
        let up = land.walk(&on_ramp, north, 100, false);
        println!(
            "from {:?} over {:?} to {:?}",
            beside.pos, on_ramp.pos, up.pos
        );
        assert!((on_ramp.pos[0] - x).abs() < 2.0, "{:?}", on_ramp.pos);
        assert!(up.pos[1] > 569.0 && up.pos[2] > 950.0, "{:?}", up.pos);
    }
}

/// The ground at its foot has a raised edge, as in many places of the original map.
#[test]
fn a_jump_leads_onto_the_ramp_of_the_chapel() {
    let Some(land) = load() else { return };
    let west = std::f32::consts::PI;
    let at_edge = land.walk(&MoveState::standing([12.0, 225.5, 300.0]), west, 60, false);
    let end = land.walk(&at_edge, west, 45, true);
    println!("from {:?} to {:?}", at_edge.pos, end.pos);
    assert!(end.pos[0] < 0.0 && end.pos[2] > 360.0, "{:?}", end.pos);
}

#[test]
fn players_can_walk_into_the_chapel() {
    check([-14.0, 224.0, 22.7], [-14.0, 200.0]);
}

/// A house stands in the sea where the map has no ground. Y92 has removed the loose stones that
/// lead there from its map and means to carry players across instead (`e279d0ee`). Here the
/// stones are still in place. The walls of the house are closed from outside, as in C++.
#[test]
fn stones_lead_to_the_porch_and_the_sword_of_the_house_in_the_sea() {
    let Some(land) = load() else { return };
    let beach = MoveState::standing([-442.5, 210.9, 84.0]);
    let over_the_stones = [[-428.1, 175.5], [-424.8, 167.6], [-427.4, 147.4]];
    let sword = [-412.93, 136.8];
    for (goal, reach) in [([-416.1, 142.5], 1.0), (sword, PICKUP_RADIUS)] {
        let mut state = beach.clone();
        for place in over_the_stones.into_iter().chain([goal]) {
            let reach = if place == goal { reach } else { 1.0 };
            let way = |state: &MoveState| [0, 1].map(|i| place[i] - state.pos[i]);
            for _ in 0..200 {
                let [x, y] = way(&state);
                if x.hypot(y) < reach {
                    break;
                }
                state = land.walk(&state, y.atan2(x), 1, false);
                assert!(state.pos[2] > land.water - 1.0, "swims at {:?}", state.pos);
            }
            let [x, y] = way(&state);
            println!("{place:?}: at {:?}", state.pos);
            assert!(x.hypot(y) < reach, "stopped at {:?}", state.pos);
        }
        assert!(state.pos[2] > 100.0, "not up at the house: {:?}", state.pos);
    }
}
