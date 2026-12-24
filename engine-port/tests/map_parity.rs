//! Compares frames of the maps in `assets/a3d` and the order of their items with the C++
//! CP437 runtime.
//!
//! `golden/cp437_maps/views.txt` lists the views; `scripts/cp437_reference/record_map_frames.sh`
//! records them.
//!
//! The C++ engines take hours for the shadows of the town of Numabe. Its views have a number
//! of patches: there is a recording of the shadows of the patches up to there around the view,
//! which are compared too, and the frame shows only these. The number after it, if any, is the
//! time of the timetable of the trains in the view.

#[path = "common/cells.rs"]
mod cells;
#[path = "common/scene.rs"]
mod scene;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::maps::trains::Trains;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::extended_cells::ExtendedCells;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::a3d::ItemId;
use bevy::prelude::*;

/// Cells of a frame, of 32,400, that may differ, see `runtime_parity.rs`.
const TOLERATED_CELLS: usize = 20;
/// Terrain cells of one view, see `runtime_parity.rs`.
const TOLERATED_SHADOWS: u32 = 5;
const TOWN: &str = "numabe/.run/fl4876_builds/live_numabe/output.a3d";

fn golden(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/cp437_maps");
    dir.join(name)
}

/// The copy that `fetch_assets.sh` makes of a map of the runtime.
fn port_map(map: &str) -> Option<String> {
    let copy = match map.strip_prefix("numabe/assets/a3d/") {
        Some(name) => format!("a3d/numabe/{name}"),
        None if map == TOWN => "a3d/numabe_town/output.a3d".to_string(),
        None => map.strip_prefix("assets/").expect("map").to_string(),
    };
    let exists = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(&copy)
        .is_file();
    if !exists {
        eprintln!("NOT COMPARED with the runtime: {copy}, see scripts/fetch_*.sh");
    }
    exists.then_some(copy)
}

/// Compares the shadows of the patches of a recording, clears the others and returns the
/// number of terrain cells that are wrong.
fn check_shadows(terrain: &mut RuntimeTerrain, name: &str) -> u32 {
    let recorded = cells::read_gz(&golden(&format!("{name}.shadows.gz")));
    let coordinate = |bytes: &[u8]| i32::from_le_bytes(bytes.try_into().unwrap());
    let recorded: HashMap<_, _> = recorded
        .chunks(16)
        .map(|patch| {
            let at = (coordinate(&patch[..4]), coordinate(&patch[4..8]));
            (at, u64::from_le_bytes(patch[8..].try_into().unwrap()))
        })
        .collect();
    let (mut compared, mut wrong) = (0, 0);
    terrain.for_each_patch_mut(|patch| match recorded.get(&(patch.x, patch.y)) {
        Some(dark) => {
            compared += 64;
            wrong += (patch.dark ^ dark).count_ones();
        }
        None => patch.dark = 0,
    });
    assert_eq!(compared, 64 * recorded.len(), "{name}: patches are missing");
    println!("{name}: {wrong} of {compared} terrain cells have the wrong shadow");
    wrong
}

/// Places and ids of the extended glyphs of the frame.
fn extended_glyphs(world: &World) -> HashSet<String> {
    let grid = world.resource::<AsciiCellGrid>();
    let glyphs = world.resource::<ExtendedCells>().visible(grid);
    glyphs.map(|(i, id)| format!("{i} {id}")).collect()
}

/// The runtime also lists the glyphs that it draws sprites and items over. Shows all.
fn uncovered_glyphs(world: &mut World, schedule: &mut Schedule) -> HashSet<String> {
    let mut place = world.resource_mut::<RuntimeWorld>();
    let all = place.instances.clone();
    place
        .instances
        .retain(|instance| matches!(instance, RuntimeInstance::Mesh { .. }));
    place.fit_mesh_bounds(&HashMap::new());
    schedule.run(world);
    let glyphs = extended_glyphs(world);
    let mut place = world.resource_mut::<RuntimeWorld>();
    place.instances = all;
    place.fit_mesh_bounds(&HashMap::new());
    glyphs
}

#[test]
fn frames_of_maps_match_the_cp437_runtime() {
    let views = std::fs::read_to_string(golden("views.txt")).expect("views");
    let mut loaded: Option<(&str, World, Schedule)> = None;
    let mut failures = Vec::new();
    for line in views.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<_> = line.split_whitespace().collect();
        let &[name, map, x, y, yaw, perspective, frame, ref town @ ..] = fields.as_slice() else {
            panic!("bad view: {line}");
        };
        if loaded.as_ref().is_none_or(|(loaded, ..)| *loaded != map) {
            let Some(copy) = port_map(map) else { continue };
            let mut world = scene::load_map(Some(&copy));
            world.resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
            world.init_resource::<ExtendedCells>();
            let mut schedule = Schedule::default();
            schedule.add_systems(render_pipeline_system);
            loaded = Some((map, world, schedule));
        }
        let (_, world, schedule) = loaded.as_mut().expect("map");
        if scene::lacks_meshes(world) {
            continue;
        }
        // Every view was rendered from scratch, without a previous camera to align to.
        world.insert_resource(GameCamera::default());
        let number = |field: &str| field.parse::<f32>().expect("number");
        let (pos, frame) = ([number(x), number(y)], frame.parse().expect("frame"));
        scene::set_view(world, pos, number(yaw), perspective == "1", frame);
        let mut shadows = Vec::new();
        if !town.is_empty() {
            let mut terrain = world.resource_mut::<RuntimeTerrain>();
            terrain.for_each_patch(|patch| shadows.push(patch.dark));
            let wrong = check_shadows(&mut terrain, name);
            if wrong > TOLERATED_SHADOWS {
                failures.push(format!("{name}: {wrong} wrong shadows"));
            }
        }
        if let Some(clock) = town.get(1) {
            world.resource_scope(|world, mut place: Mut<RuntimeWorld>| {
                let trains = world.resource::<Trains>();
                trains.place(
                    number(clock).into(),
                    world.resource::<MeshRegistry>(),
                    &mut place,
                );
                assert!(!place.trains.is_empty(), "{name}: no trains");
            });
        }
        schedule.run(world);
        world.resource_mut::<RuntimeWorld>().trains.clear();
        let mut shadows = shadows.into_iter();
        let mut terrain = world.resource_mut::<RuntimeTerrain>();
        terrain.for_each_patch_mut(|patch| patch.dark = shadows.next().unwrap_or(patch.dark));

        let expected = cells::read_gz(&golden(&format!("{name}.cells.gz")));
        let width = world.resource::<RenderConfig>().ascii_width as usize;
        let grid = world.resource::<AsciiCellGrid>();
        assert_eq!(expected.len(), 3 * grid.char_indices.len(), "{name}");
        let differing = cells::differing(grid, &expected, width);
        println!("{name}: {} cells differ", differing.len());
        let actual = extended_glyphs(world);
        let glyphs = golden(&format!("{name}.glyphs.gz"));
        if glyphs.is_file() {
            let expected = String::from_utf8(cells::read_gz(&glyphs)).expect("text");
            let expected: HashSet<_> = expected.lines().map(str::to_string).collect();
            assert!(actual.is_subset(&expected), "{name}: extended glyphs");
            let actual = uncovered_glyphs(world, schedule);
            let different = actual.symmetric_difference(&expected).count();
            println!(
                "{name}: {different} of {} extended glyphs differ",
                expected.len()
            );
            if different > TOLERATED_CELLS {
                failures.push(format!("{name}: {different} extended glyphs differ"));
            }
        } else if !actual.is_empty() {
            println!("{name}: NOT COMPARED: {} extended glyphs", actual.len());
        }
        if differing.len() > TOLERATED_CELLS {
            let first = differing[..10].join("\n  ");
            failures.push(format!(
                "{name}: {} cells differ\n  {first}",
                differing.len()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The server gives items their numbers in this order.
#[test]
fn items_are_found_in_the_order_of_the_cp437_runtime() {
    let recorded = std::fs::read_to_string(golden("items.txt")).expect("items");
    let mut maps_with_items = 0;
    for block in recorded.split("map ").skip(1) {
        let mut lines = block.lines();
        let map = lines.next().and_then(|line| line.split(' ').next());
        let expected: Vec<_> = lines
            .filter_map(|line| {
                let fields: Vec<f32> = line
                    .split(' ')
                    .skip(1)
                    .map(|field| field.parse().expect("number"))
                    .collect();
                let &[id, style, x, y, z, story_id] = fields.as_slice() else {
                    panic!("bad item: {line}");
                };
                let (id, style) = (id as i32, style as i32);
                let item = ItemId::Definition { id, style, kind: 0 };
                Some((item.definition()?, [x, y, z], story_id as i32))
            })
            .collect();
        let Some(copy) = port_map(map.expect("map")) else {
            continue;
        };
        let choice = MapChoice {
            map: Some(copy),
            ..Default::default()
        };
        let items = load_map(&choice, &Progress::default()).expect("map");
        let items = items.map.data.items;
        assert_eq!(items.len(), expected.len(), "{map:?}");
        for (item, (definition, pos, story_id)) in items.iter().zip(&expected) {
            assert_eq!((item.definition, item.story_id), (*definition, *story_id));
            // The recording has six digits.
            assert!(
                (0..3).all(|i| (item.pos[i] - pos[i]).abs() < 1e-5 * pos[i].abs().max(1.0)),
                "{map:?}: {item:?} instead of {pos:?}"
            );
        }
        maps_with_items += u32::from(!items.is_empty());
    }
    println!("{maps_with_items} maps with items");
}
