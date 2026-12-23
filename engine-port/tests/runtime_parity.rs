//! Compares whole frames and the terrain shadows with the C++ CP437 runtime.
//!
//! `golden/cp437_frames` holds what the original renderer draws of the same map with
//! the same cameras: `views.txt` lists the views, `<view>.cells.gz` has the glyph and
//! the foreground and background palette index of each cell. `scripts/cp437_reference` records
//! them.

#[path = "common/cells.rs"]
mod cells;
#[path = "common/scene.rs"]
mod scene;

use std::path::PathBuf;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::sprite_atlas::SpriteRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::terrain::shadow::{LIGHT_DIR, update_terrain_dark};
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::{INST_USE_TREE, INST_VISIBLE, RuntimeInstance};
use bevy::prelude::*;

/// Cells of a frame, of 32,400, that may differ. Where meshes overlap or their edges are
/// equally far away, the result depends on the order in which they are drawn. That of C++
/// follows from how the C library sorts.
const TOLERATED_CELLS: usize = 20;

/// Terrain cells, of 312,064, whose shadow may differ. Where the light crosses a sprite
/// and a mesh, C++ sometimes forgets the sprite, depending on the order of its instances.
const TOLERATED_SHADOWS: u32 = 5;

fn golden(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/cp437_frames");
    dir.join(name)
}

fn read_gz(name: &str) -> Vec<u8> {
    cells::read_gz(&golden(name))
}

/// The lines of a table, split into fields.
fn read_table(name: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(golden(name)).expect(name);
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

fn number<T: std::str::FromStr>(field: &str) -> T {
    field.parse().ok().expect("number")
}

fn add_actors(world: &mut World) {
    let actors = read_table("actors.txt");
    world.resource_scope(|world, mut runtime_world: Mut<RuntimeWorld>| {
        for actor in &actors {
            runtime_world.instances.push(RuntimeInstance::Sprite {
                sprite_name: actor[0].clone(),
                pos: [&actor[1], &actor[2], &actor[3]].map(|v| number(v)),
                yaw: number(&actor[4]),
                anim: number(&actor[5]),
                frame: number(&actor[6]),
                reps: [0; 4],
                bbox: [0.0; 6],
                flags: INST_VISIBLE | INST_USE_TREE,
            });
        }
        runtime_world.fit_sprite_bounds(&world.resource::<SpriteRegistry>().loaded);
    });
}

/// `record.cpp` leaves the items out of the map, and with them their shadows.
fn remove_items(world: &mut World) {
    let mut terrain = world.remove_resource::<RuntimeTerrain>().unwrap();
    let mut runtime_world = world.remove_resource::<RuntimeWorld>().unwrap();
    let meshes = &world.resource::<MeshRegistry>().loaded;
    let sprites = &world.resource::<SpriteRegistry>().loaded;
    runtime_world.instances.retain(|inst| !inst.is_item());
    runtime_world.fit_mesh_bounds(meshes);
    update_terrain_dark(
        &mut terrain,
        &runtime_world,
        meshes,
        sprites,
        LIGHT_DIR,
        || (),
    );
    world.insert_resource(terrain);
    world.insert_resource(runtime_world);
}

fn check_shadows(world: &World) {
    let expected = read_gz("shadows.bin.gz");
    let mut patches = 0;
    let mut wrong = 0;
    for patch in expected.chunks(16) {
        let coordinate = |i: usize| i32::from_le_bytes(patch[i..i + 4].try_into().unwrap());
        let dark = u64::from_le_bytes(patch[8..].try_into().unwrap());
        let terrain = world.resource::<RuntimeTerrain>();
        let actual = terrain
            .get_patch_at(coordinate(0), coordinate(4))
            .expect("patch");
        patches += 1;
        wrong += (actual.dark ^ dark).count_ones();
    }
    assert_eq!(patches, 4876);
    println!("{wrong} terrain cells with the wrong shadow");
    assert!(wrong <= TOLERATED_SHADOWS, "{wrong} wrong shadows");
}

#[test]
fn frames_match_the_cp437_runtime() {
    let mut world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    remove_items(&mut world);
    check_shadows(&world);

    world.resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
    let width = world.resource::<RenderConfig>().ascii_width as usize;
    let mut schedule = Schedule::default();
    schedule.add_systems(render_pipeline_system);

    let mut failures = Vec::new();
    let mut has_actors = false;
    let mut views = read_table("views.txt");
    views.sort_by_key(|view| view[6].clone());
    assert_eq!(views.len(), 7);
    for view in views {
        if view[6] == "1" && !has_actors {
            add_actors(&mut world);
            has_actors = true;
        }
        // Every view was rendered from scratch, without a previous camera to align to.
        world.insert_resource(GameCamera::default());
        let pos = [number(&view[1]), number(&view[2])];
        scene::set_view(
            &mut world,
            pos,
            number(&view[3]),
            view[4] == "1",
            number(&view[5]),
        );
        schedule.run(&mut world);

        let name = &view[0];
        let expected = read_gz(&format!("{name}.cells.gz"));
        let grid = world.resource::<AsciiCellGrid>();
        assert_eq!(expected.len(), 3 * grid.char_indices.len(), "{name}");
        let differing = cells::differing(grid, &expected, width);
        println!("{name}: {} cells differ", differing.len());
        if differing.len() > TOLERATED_CELLS {
            let first = &differing[..differing.len().min(10)];
            failures.push(format!(
                "{name}: {} cells differ\n  {}",
                differing.len(),
                first.join("\n  ")
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
