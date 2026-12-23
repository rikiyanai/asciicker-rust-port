//! Players stand where they start, on every map of the menu.

use asciicker_engine::maps::load::{LoadedMap, Progress, load_map};
use asciicker_engine::maps::{MapChoice, available_maps};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_sim::a3d::Map;
use asciicker_sim::movement::{Mount, MoveInput, MoveState, StepWorld, step};

#[test]
fn players_stand_where_they_start() {
    let mut failures = Vec::new();
    for entry in available_maps() {
        let choice = MapChoice {
            map: entry.map,
            ..MapChoice::default()
        };
        let loaded = load_map(&choice, &Progress::default()).expect("map");
        let LoadedMap {
            terrain,
            world,
            meshes,
            map,
            ..
        } = loaded;
        let surroundings = MapSurroundings::new(&terrain, &world, &meshes);
        let start = map.start.pos;
        let mut state = MoveState::standing(start);
        let mut depth = 0.0;
        for i in 1..=200 {
            let around = StepWorld {
                map: &surroundings,
                blocks: &[],
                sphere: None,
                water: map.water,
                time_us: i * 15_000,
            };
            let (next, result) = step(&state, &MoveInput::default(), Mount::None, &around);
            (state, depth) = (next, result.depth);
        }
        // Maps may let players fall from their own start. All others put them on the ground.
        let file = Map::read(&std::fs::read(&map.path).expect("map")).expect("map");
        let fall = if file.start.is_some() { 250.0 } else { 20.0 };
        let moved = [0, 1, 2].map(|i| state.pos[i] - start[i]);
        println!(
            "{}: {start:?}, own {}, moved {moved:?}, depth {depth}",
            entry.title,
            file.start.is_some()
        );
        let is_still = moved[0].hypot(moved[1]) < 1.0 && moved[2].abs() < fall;
        if !is_still || state.vel[2].abs() > 1.0 || depth > 0.0 {
            failures.push(entry.title);
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
