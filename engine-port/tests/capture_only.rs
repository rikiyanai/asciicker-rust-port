//! Captures of the game and the other tests draw with a [`RenderDebugGrid`], players without one.
//! Both must see the same.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::debug_cells::RenderDebugGrid;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::waterfalls::Waterfalls;
use asciicker_engine::terrain::RuntimeTerrain;
use bevy::prelude::*;

const SIZE: [u32; 2] = [110, 70];

fn draw(world: &mut World) -> [Vec<u32>; 3] {
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world
        .run_system_cached(render_pipeline_system)
        .expect("a picture");
    let grid = world.resource::<AsciiCellGrid>();
    let colors = |colors: &[[u8; 4]]| colors.iter().map(|c| u32::from_le_bytes(*c)).collect();
    [
        grid.char_indices
            .iter()
            .map(|&glyph| glyph.into())
            .collect(),
        colors(&grid.fg_colors),
        colors(&grid.bg_colors),
    ]
}

#[test]
fn the_debug_grid_changes_nothing_in_the_picture() {
    let mut world = scene::load();
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    let falls = Waterfalls::of(world.resource::<RuntimeTerrain>());
    // Ground, the sea with ripples, meshes and falling water.
    let views: Vec<_> = falls
        .0
        .iter()
        .take(2)
        .map(|fall| (fall.lip.map(|v| v as f32), fall.downhill as f32 + 90.0))
        .collect();
    assert_eq!(views.len(), 2);
    world.insert_resource(falls);
    let mut pictures = Vec::new();
    for mode in [
        ShapeVectorMode::OriginalOnly,
        ShapeVectorMode::Combined,
        ShapeVectorMode::HarriPriority,
    ] {
        world.resource_mut::<ShapeVectorConfig>().mode = mode;
        for (i, &(place, yaw)) in views.iter().enumerate() {
            scene::set_view(&mut world, place, yaw, i == 1, 40);
            world.init_resource::<RenderDebugGrid>();
            let with = draw(&mut world);
            let debug = world.remove_resource::<RenderDebugGrid>().expect("a grid");
            let glyphs = debug.cells.iter().map(|cell| u32::from(cell.final_glyph));
            assert!(glyphs.eq(with[0].iter().copied()), "it tells of {mode:?}");
            let without = draw(&mut world);
            assert!(with == without, "view {i} of {mode:?} looks different");
            pictures.push(without);
        }
    }
    // Not the same picture six times, which would prove little.
    for (i, picture) in pictures.iter().enumerate() {
        assert!(!pictures[..i].contains(picture), "picture {i} is not new");
    }
}
