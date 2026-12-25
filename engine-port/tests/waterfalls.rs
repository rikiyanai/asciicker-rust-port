//! The waterfalls of the original map, drawn by the game.
//!
//! `WATERFALL_PICTURES=<folder> cargo test --test waterfalls -- --ignored write_pictures` writes
//! what they look like.

#[path = "common/golden.rs"]
#[allow(dead_code)]
mod golden;
#[path = "common/pictures.rs"]
#[allow(dead_code)]
mod pictures;
#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::path::PathBuf;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::WaterConfig;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::waterfalls::{Fall, Waterfalls};
use asciicker_engine::terrain::RuntimeTerrain;
use bevy::prelude::*;
use pictures::save;

const SIZE: [u32; 2] = [110, 70];

fn load() -> World {
    let mut world = scene::load();
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world
}

/// The waterfalls of the map, with the view of a camera that looks at each.
fn views(world: &World) -> Vec<(Fall, [f32; 2], f32)> {
    let falls = Waterfalls::of(world.resource::<RuntimeTerrain>()).0;
    assert!(!falls.is_empty(), "the original map has waterfalls");
    let view = |fall: Fall| {
        let place = fall.lip.map(|v| v as f32);
        let yaw = fall.downhill as f32 + 90.0;
        (fall, place, yaw)
    };
    falls.into_iter().map(view).collect()
}

fn draw(world: &mut World, falls: &[Fall], time: f32) -> Vec<(u16, [u8; 4], [u8; 4])> {
    world.insert_resource(Waterfalls(falls.to_vec()));
    world.resource_mut::<WaterConfig>().ripple_time = time;
    world
        .run_system_cached(render_pipeline_system)
        .expect("a picture");
    let grid = world.resource::<AsciiCellGrid>();
    let places = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)));
    places.map(|(x, y)| grid.cell_at(x, y)).collect()
}

#[test]
fn every_waterfall_is_seen() {
    let mut world = load();
    for (fall, place, yaw) in views(&world) {
        for perspective in [false, true] {
            scene::set_view(&mut world, place, yaw, perspective, 0);
            let falls = [fall.clone()];
            let [without, with] = [&[], &falls[..]].map(|falls| draw(&mut world, falls, 1.0));
            let covered = without.iter().zip(&with).filter(|(a, b)| a != b).count();
            let name = &fall.name;
            // The smallest is 7 cells wide, and the shadow of the player lies on it.
            assert!(covered > 60, "{name}: only {covered} cells of water");
            assert!(covered < 3000, "{name}: {covered} cells of water");
        }
    }
}

/// The cliffs show in which order patches are drawn: at the north cove one covers the grid line of
/// its neighbor in a single cell. `scripts/cp437_reference/record_views.sh` records C++, which has
/// no waterfalls.
#[test]
fn the_ground_around_them_is_that_of_cpp() {
    let mut world = load();
    if scene::lacks_meshes(&world) {
        return;
    }
    scene::remove_items(&mut world);
    world.resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
    let views = golden::read_table("waterfalls/views.txt");
    let recorded = golden::read_gz("waterfalls/views.cells.gz");
    let mut wrong = Vec::new();
    // Like C++, the camera of a view depends on the one before.
    for (view, expected) in views
        .iter()
        .zip(recorded.chunks((3 * SIZE[0] * SIZE[1]) as usize))
    {
        let [x, y, yaw] = [1, 2, 4].map(|i| golden::number::<f32>(&view[i]));
        scene::set_view(&mut world, [x, y], yaw, false, 0);
        world.insert_resource(Time::<()>::default());
        draw(&mut world, &[], 0.0);
        let cells = golden::differing_cells(world.resource::<AsciiCellGrid>(), expected);
        wrong.extend(
            cells
                .iter()
                .map(|cell| format!("{}: {cell}", view[1..5].join(" "))),
        );
    }
    assert_eq!(
        recorded.len(),
        views.len() * (3 * SIZE[0] * SIZE[1]) as usize
    );
    assert!(wrong.is_empty(), "other cells than C++: {wrong:#?}");
}

#[test]
#[ignore = "writes pictures to the folder WATERFALL_PICTURES"]
fn write_pictures() {
    let folder = PathBuf::from(std::env::var_os("WATERFALL_PICTURES").expect("a folder"));
    let mut world = load();
    for (fall, place, yaw) in views(&world) {
        for (view, aside) in [("front", 0.0), ("side", 45.0)] {
            scene::set_view(&mut world, place, yaw + aside, false, 0);
            for (i, time) in [1.0, 1.2].into_iter().enumerate() {
                draw(&mut world, std::slice::from_ref(&fall), time);
                let file = folder.join(format!("{}-{view}-{i}.png", fall.name));
                save(&file, world.resource::<AsciiCellGrid>());
            }
        }
    }
}
