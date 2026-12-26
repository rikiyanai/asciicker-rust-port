//! Players stand where they start, on every map of the menu.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use asciicker_engine::maps::load::{LoadedMap, Progress, load_map};
use asciicker_engine::maps::{MapChoice, available_maps};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::session::rules::Rules;
use asciicker_sim::a3d::{Geometry, Map};
use asciicker_sim::client::{Actor, ClientSession};
use asciicker_sim::creatures;
use asciicker_sim::movement::{
    Mount, MoveInput, MoveState, StepWorld, Surroundings, item_height, step,
};
use asciicker_sim::protocol::Contract;
use asciicker_sim::transport::MemoryServer;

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

/// A creature is of no use on an island that nobody reaches, be it tame or wild.
#[test]
fn players_can_walk_to_the_creatures() {
    let mut maps = 0;
    for entry in available_maps() {
        // The original map has no name here.
        let stem = |map: &String| Some(Path::new(map).file_stem()?.to_string_lossy().into_owned());
        let stem = entry.map.as_ref().and_then(stem);
        let stem = stem.unwrap_or_else(|| "original_game_map_y8".into());
        let living = creatures::of_map(&stem).len();
        if living == 0 {
            continue;
        }
        maps += 1;
        let choice = MapChoice {
            map: entry.map.clone(),
            ..MapChoice::default()
        };
        let loaded = load_map(&choice, &Progress::default()).expect("map");
        let surroundings = Arc::new(MapSurroundings::new(
            &loaded.terrain,
            &loaded.world,
            &loaded.meshes,
        ));
        let transport = MemoryServer::new(2);
        let connector = transport.connector();
        let rules = Rules::new(2, false, Geometry::Flat, &loaded.terrain);
        let mut server = rules.serve(&loaded.map, surroundings.clone(), Box::new(transport));
        let connect = Box::new(move || Box::new(connector.connect()) as _);
        let mut client = ClientSession::new(connect, Contract::numabe(), "Ann", "");
        for tick in 1..=5 {
            client.update(tick * 33_334);
            server.update(Duration::from_micros(33_334));
            client.update(tick * 33_334);
        }
        let world = client.world();
        let is_creature = |actor: &&Actor| {
            let look = world
                .appearance(actor.id)
                .filter(|_| !world.is_player(actor.id));
            look.is_some_and(|look| creatures::with_skin(look.skin).is_some())
        };
        let places: Vec<_> = world
            .actors()
            .filter(is_creature)
            .map(|a| a.state.pos)
            .collect();
        println!(
            "{}: {:?}, creatures at {places:?}",
            entry.title, loaded.map.start.pos
        );
        assert_eq!(places.len(), living, "{}", entry.title);
        for place in places {
            let mut state = MoveState::standing(loaded.map.start.pos);
            let mut nearest = f32::INFINITY;
            for i in 1..=2000 {
                let way = [0, 1].map(|i| place[i] - state.pos[i]);
                let distance = way[0].hypot(way[1]);
                nearest = nearest.min(distance);
                let input = MoveInput {
                    force: [way[0] / distance, way[1] / distance, 0.0],
                    ..MoveInput::default()
                };
                let around = StepWorld {
                    map: &*surroundings,
                    blocks: &[],
                    sphere: None,
                    water: loaded.map.water,
                    time_us: i * 15_000,
                };
                state = step(&state, &input, Mount::None, &around).0;
            }
            assert!(nearest < 6.0, "{}: {place:?}, {nearest} away", entry.title);
        }
    }
    assert!(maps > 0, "the original map is always there");
}

/// In C++ they lie on the terrain below the floor, where nobody sees them.
#[test]
fn items_of_the_original_map_lie_on_the_floors_of_its_buildings() {
    let loaded = load_map(&MapChoice::default(), &Progress::default()).expect("map");
    let map = MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes);
    let mut raised = 0;
    for item in &loaded.map.data.items {
        let [x, y, z] = item.pos;
        let Some(terrain) = map.terrain_height(x, y) else {
            continue; // Beside the map.
        };
        let height = item_height(&map, item.pos, terrain);
        if height > terrain {
            println!(
                "{} at {:?}, terrain {terrain}, floor {height}",
                item.definition, item.pos
            );
            assert!((height - z).abs() < 6.0);
            raised += usize::from(height > terrain + 8.0);
        }
    }
    assert_eq!(raised, 5, "two helmets, two shields and a sword");
}
