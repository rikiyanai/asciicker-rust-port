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

    /// Walks and jumps with dry feet to within `reach` of the goal, without a stop: where somebody
    /// is then. Of all ways that were begun, the one that has come nearest goes on first.
    fn go(&self, from: &MoveState, goal: [f32; 3], reach: f32) -> Option<MoveState> {
        let distance = |state: &MoveState| {
            let [x, y, z] = [0, 1, 2].map(|i| state.pos[i] - goal[i]);
            x.hypot(y).max(z.abs() / 24.0 * reach)
        };
        let mut places: HashMap<[i32; 3], ()> = HashMap::new();
        let mut open: BTreeMap<_, Vec<_>> = BTreeMap::new();
        open.insert(0, vec![from.clone()]);
        while let Some(mut nearest) = open.first_entry() {
            let Some(from) = nearest.get_mut().pop() else {
                nearest.remove();
                continue;
            };
            if distance(&from) < reach {
                return Some(from);
            }
            if places.len() > 1500 {
                break;
            }
            for (way, jump) in (0..8u8).flat_map(|way| [(way, false), (way, true)]) {
                let angle = f32::from(way) * FRAC_PI_4;
                let mut end = self.walk(&from, angle, 5, jump);
                for _ in 0..100 {
                    if end.is_grounded() {
                        break;
                    }
                    end = self.walk(&end, angle, 1, false);
                }
                let [x, y, z] = end.pos;
                let place = [x, y, z / 16.0].map(|v| v.floor() as i32);
                let is_dry = end.is_grounded() && z > self.water - 1.0;
                if is_dry && places.insert(place, ()).is_none() {
                    open.entry((distance(&end) * 2.0) as i32)
                        .or_default()
                        .push(end);
                }
            }
        }
        None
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

/// Two houses and a ship stand in the sea where the map has no ground. Y92 has removed the loose
/// stones that lead there from its map and carries players across instead (`5fa8b311`). Here the
/// stones are still in place, and nobody needs to be carried. The walls of the houses are in
/// strips, see `walls_in_strips` in `scripts/import_y92_maps.py`.
fn visit(places: &[(&str, [f32; 3])]) {
    let Some(land) = load() else { return };
    let beach = ("beach", [-442.5, 210.9, 84.0]);
    let mut state = MoveState::standing(beach.1);
    for (name, goal) in places.iter().chain([&beach]) {
        let end = land.go(&state, *goal, 2.0);
        println!("{name}: {:?}", end.as_ref().map(|end| end.pos));
        state = end.unwrap_or_else(|| panic!("nobody gets to: {name}"));
    }
}

#[test]
fn players_fetch_the_helmet_from_the_first_house_in_the_sea() {
    let stone = ("last stone", [-427.4, 147.4, 92.0]);
    let door = ("door", [-417.3, 140.8, 111.0]);
    let inside = ("inside", [-413.1, 145.8, 111.0]);
    let helmet = ("helmet", [-416.0, 153.9, 111.0]);
    visit(&[stone, door, inside, helmet, inside, door, stone]);
}

#[test]
fn players_get_into_the_second_house_in_the_sea_and_onto_the_ship() {
    let pier = ("pier", [-409.2, 181.1, 85.0]);
    let door = ("door", [-400.0, 169.7, 114.0]);
    let inside = ("inside", [-405.2, 165.7, 114.0]);
    let wall = ("western wall", [-409.3, 164.0, 114.0]);
    let rail = ("rail of the ship", [-377.5, 168.0, 137.0]);
    let stern = ("stern", [-364.8, 168.5, 176.0]);
    visit(&[
        pier, door, inside, wall, inside, door, rail, stern, rail, door, pier,
    ]);
}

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
