//! Compares whole frames of all modes and many sizes with those that the renderer drew before it
//! was made faster. Not a comparison with C++; that is `runtime_parity`.
//!
//! `RECORD_RENDER_FRAMES=1` writes the frames again, for changes that are meant to be visible.

#[path = "common/golden.rs"]
#[allow(dead_code)]
mod golden;
#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::io::Write;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::resolve_bridge::XTERM_256_PALETTE;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::spherical::Planet;
use asciicker_sim::movement::spherical::Sphere;
use bevy::prelude::*;
use flate2::Compression;
use flate2::write::GzEncoder;
use golden::{golden, number, read_gz, read_table};

/// Glyph, foreground and background of every cell, as palette indices.
fn cells(grid: &AsciiCellGrid) -> Vec<u8> {
    let index = |[r, g, b, _]: [u8; 4]| {
        let found = XTERM_256_PALETTE.iter().position(|&c| c == [r, g, b]);
        found.expect("color of the palette") as u8
    };
    let colors = grid.fg_colors.iter().zip(&grid.bg_colors);
    let cells = grid.char_indices.iter().zip(colors);
    cells
        .flat_map(|(&glyph, (&fg, &bg))| [glyph as u8, index(fg), index(bg)])
        .collect()
}

fn record(name: &str, cells: &[u8]) {
    let file = std::fs::File::create(golden(name)).expect(name);
    let mut encoder = GzEncoder::new(file, Compression::best());
    encoder.write_all(cells).expect(name);
    encoder.finish().expect(name);
}

#[test]
fn frames_stay_as_they_were() {
    let is_recording = std::env::var_os("RECORD_RENDER_FRAMES").is_some();
    let mut scene = None;
    let mut failures = Vec::new();
    for view in read_table("render_frames/views.txt") {
        if view[0] == "map" {
            let map = Some(view[1].as_str()).filter(|map| *map != "-");
            let map = map.map(|map| format!("a3d/numabe/{map}"));
            let assets = golden("../../assets");
            if map.as_ref().is_some_and(|map| !assets.join(map).exists()) {
                eprintln!("NOT COMPARED: {map:?} is missing, see scripts/fetch_assets.sh");
                scene = None;
                continue;
            }
            let world = scene::load_map(map.as_deref());
            let mut schedule = Schedule::default();
            schedule.add_systems(render_pipeline_system);
            let numbers: Vec<f32> = view[2..].iter().map(|field| number(field)).collect();
            let sphere = numbers.split_first().map(|(&kappa, anchor)| {
                Sphere::new(kappa, anchor.try_into().expect("anchor")).expect("curvature")
            });
            scene = (!scene::lacks_meshes(&world)).then_some((world, schedule, sphere));
            continue;
        }
        let Some((world, schedule, sphere)) = &mut scene else {
            continue;
        };
        let [width, height] = [&view[6], &view[7]].map(|v| number(v));
        world.insert_resource(RenderConfig {
            ascii_width: width,
            ascii_height: height,
        });
        world.insert_resource(AsciiCellGrid::new(width, height));
        world.resource_mut::<ShapeVectorConfig>().mode =
            ShapeVectorMode::parse(&view[8]).expect("mode");
        let pos: [f32; 2] = [number(&view[1]), number(&view[2])];
        let is_perspective = view[4] == "1";
        let planet = sphere.map(|sphere| Planet {
            sphere,
            pose: sphere.pose_at(pos[0], pos[1]),
            first_person: is_perspective,
            pitch: number(&view[5]),
        });
        world.insert_resource(GameCamera {
            planet,
            ..default()
        });
        scene::set_view(
            world,
            pos,
            number(&view[3]),
            is_perspective,
            sphere.map_or_else(|| number(&view[5]), |_| 0),
        );
        schedule.run(world);

        let actual = cells(world.resource::<AsciiCellGrid>());
        let file = format!("render_frames/{}.cells.gz", view[0]);
        if is_recording {
            record(&file, &actual);
            continue;
        }
        let expected = read_gz(&file);
        assert_eq!(actual.len(), expected.len(), "{}", view[0]);
        let pairs = actual.chunks(3).zip(expected.chunks(3)).enumerate();
        let differing: Vec<_> = pairs.filter(|(_, (a, b))| a != b).collect();
        if let Some((i, (actual, expected))) = differing.first() {
            let (x, y) = (i % width as usize, i / width as usize);
            failures.push(format!(
                "{}: {} cells differ, first ({x}, {y}): {actual:?} instead of {expected:?}",
                view[0],
                differing.len()
            ));
        }
    }
    assert!(!is_recording, "recorded, not compared");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
