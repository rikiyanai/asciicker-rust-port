//! End-to-end CPU render pipeline benchmark (REND-10).
//!
//! Runs the real `render_pipeline_system` headlessly (no window, no GPU) on the
//! map of the game, on the campus map, on one that covers a sphere and in the town (see
//! `scripts/fetch_numabe.sh`), and reports the median, the fastest tenth and the median of each part from `PipelineTiming`, for each of the three
//! render modes.
//!
//! The columns `fixed` time a constant calculation on one thread before and after the row. If
//! they differ from row to row, the machine was busy with something else.
//!
//! ```bash
//! cargo bench --bench render_bench              # all scenes and modes
//! cargo bench --bench render_bench -- combined  # only rows containing "combined"
//! # Other sizes than 240x135, and the perspective that the game starts with:
//! RENDER_BENCH_GRIDS=160x90,480x270 RENDER_BENCH_PERSPECTIVE=1 cargo bench --bench render_bench
//! ```
//!
//! Every row also prints a hash of the final cell grid over one 30-frame orbit.
//! The hash is NOT a correctness baseline (see R14-SYNTH-BAN in
//! `tests/golden_pipeline.rs`). It only shows whether two builds on the same
//! machine produce the same output, i.e. whether an optimization changed pixels.

#[path = "../tests/common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::debug_cells::RenderDebugGrid;
use asciicker_engine::render::parallel::task_pools;
use asciicker_engine::render::pipeline::{PipelineTiming, render_pipeline_system};
use asciicker_engine::render::shape_vector::{
    ShapeVectorConfig, ShapeVectorFrameStats, ShapeVectorMode,
};
use asciicker_engine::render::spherical::Planet;
use asciicker_sim::movement::spherical::Sphere;
use bevy::prelude::*;

const ORBIT_FRAMES: usize = 30;
const MEASURED_ORBITS: usize = 3;
/// 60 fps frame budget in milliseconds.
const BUDGET_MS: f64 = 1000.0 / 60.0;

/// Name, map file and camera position (x, y); z is taken from the terrain height at that point.
const SCENES: [(&str, Option<&str>, [f32; 2]); 4] = [
    ("spawn", None, [0.0, 15.0]),
    ("campus", Some("a3d/numabe/sbu_work.a3d"), [978.86, 986.82]),
    ("sphere", Some(SPHERE_MAP), [-2.8, -73.6]),
    ("town", Some("a3d/numabe_town/output.a3d"), [1787.0, 1559.0]),
];
/// A map that covers a sphere, with its curvature and anchor. See `scripts/fetch_assets.sh`.
const SPHERE_MAP: &str = "a3d/numabe/game_map_y8_s3_local.a3d";
const SPHERE: (f32, [f32; 3]) = (1.598_057_7e-4, [26.0, 26.0, 55.0]);

const MODES: [ShapeVectorMode; 3] = [
    ShapeVectorMode::OriginalOnly,
    ShapeVectorMode::Combined,
    ShapeVectorMode::HarriPriority,
];

/// The grid sizes to measure.
fn grids() -> Vec<RenderConfig> {
    let Ok(list) = std::env::var("RENDER_BENCH_GRIDS") else {
        return vec![RenderConfig::default()];
    };
    let parse = |size: &str| {
        let (width, height) = size.split_once('x')?;
        Some(RenderConfig {
            ascii_width: width.parse().ok()?,
            ascii_height: height.parse().ok()?,
        })
    };
    let sizes = list.split(',').map(parse).collect::<Option<_>>();
    sizes.expect("RENDER_BENCH_GRIDS must be a list of WIDTHxHEIGHT")
}

/// Place the camera for one frame of a 360-degree orbit around `pos`.
fn set_frame(world: &mut World, pos: [f32; 2], perspective: bool, frame: usize) {
    let yaw = 45.0 + 360.0 * frame as f32 / ORBIT_FRAMES as f32;
    scene::set_view(world, pos, yaw, perspective, frame as u64);
}

/// The time in milliseconds of a calculation that is always the same.
fn fixed_calculation() -> f64 {
    let start = Instant::now();
    let mut x = black_box(1u64);
    for i in 0..6_000_000u64 {
        x = (x ^ i).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23);
    }
    black_box(x);
    start.elapsed().as_secs_f64() * 1000.0
}

/// The value that `percent` of `values` are below.
fn percentile(values: &mut [f64], percent: usize) -> f64 {
    values.sort_by(f64::total_cmp);
    values[(values.len() * percent / 100).min(values.len() - 1)]
}

fn fnv1a(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash = (*hash ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
}

fn hash_frame(hash: &mut u64, world: &World) {
    let grid = world.resource::<AsciiCellGrid>();
    for i in 0..grid.cells_count() {
        fnv1a(hash, &grid.char_indices[i].to_le_bytes());
        fnv1a(hash, &grid.fg_colors[i]);
        fnv1a(hash, &grid.bg_colors[i]);
    }
    // Exact match distances: catches float drift too small to change a glyph.
    let stats = world.resource::<ShapeVectorFrameStats>();
    fnv1a(hash, &stats.matched_distance_sum.to_bits().to_le_bytes());
    fnv1a(hash, &stats.threshold_distance_sum.to_bits().to_le_bytes());
}

fn main() {
    // `cargo bench` passes `--bench`; anything else is a row filter.
    let filter = std::env::args().skip(1).find(|a| !a.starts_with('-'));

    // Same thread split as the game (DefaultPlugins), not every core.
    task_pools().task_pool_options.create_default_pools();
    let perspective = std::env::var_os("RENDER_BENCH_PERSPECTIVE").is_some();
    println!(
        "{:<32} {:>6} {:>6} {:>6} {:>6} | {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} | {:>5} {:>5} | output hash",
        "scene/mode (ms)",
        "median",
        "10%",
        "95%",
        "<16.7",
        "proj",
        "clear",
        "land",
        "mesh",
        "shade",
        "water",
        "cells",
        "waves",
        "match",
        "out",
        "sprit",
        "fixed",
        "after",
    );

    let grids = grids();
    for (scene, map, pos) in SCENES {
        let rows: Vec<_> = grids
            .iter()
            .flat_map(|grid| MODES.map(|mode| (grid, mode)))
            .map(|(grid, mode)| {
                let (width, height) = (grid.ascii_width, grid.ascii_height);
                let row = format!("{scene}/{width}x{height}/{}", mode.as_str());
                (grid, mode, row)
            })
            .filter(|(_, _, row)| filter.as_ref().is_none_or(|f| row.contains(f.as_str())))
            .collect();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        if rows.is_empty() {
            continue;
        }
        if map.is_some_and(|map| !assets.join(map).exists()) {
            println!("{scene}: the map is missing, see scripts/fetch_assets.sh");
            continue;
        }
        let mut world = scene::load_map(map);
        // Only captures of the game have it.
        world.remove_resource::<RenderDebugGrid>();
        if map == Some(SPHERE_MAP) {
            let sphere = Sphere::new(SPHERE.0, SPHERE.1).expect("curvature");
            world.resource_mut::<GameCamera>().planet = Some(Planet {
                sphere,
                pose: sphere.pose_at(pos[0], pos[1]),
                first_person: false,
                pitch: 0.0,
            });
        }
        let mut schedule = Schedule::default();
        schedule.add_systems(render_pipeline_system);
        for (grid, mode, row) in rows {
            let (width, height) = (grid.ascii_width, grid.ascii_height);
            world.insert_resource(grid.clone());
            // The renderer takes its size from the cells.
            world.insert_resource(AsciiCellGrid::new(width, height));
            world.resource_mut::<ShapeVectorConfig>().mode = mode;

            // Warm-up orbit doubles as the output-hash orbit.
            let mut hash = 0xcbf2_9ce4_8422_2325;
            for frame in 0..ORBIT_FRAMES {
                set_frame(&mut world, pos, perspective, frame);
                schedule.run(&mut world);
                hash_frame(&mut hash, &world);
            }
            let cells = world.resource::<AsciiCellGrid>();
            assert_eq!([cells.width, cells.height], [width, height]);

            let fixed = fixed_calculation();
            let mut totals = Vec::with_capacity(ORBIT_FRAMES * MEASURED_ORBITS);
            let mut stages = [const { Vec::new() }; 11];
            for i in 0..ORBIT_FRAMES * MEASURED_ORBITS {
                set_frame(&mut world, pos, perspective, i % ORBIT_FRAMES);
                let start = Instant::now();
                schedule.run(&mut world);
                totals.push(start.elapsed().as_secs_f64() * 1000.0);
                let t = world.resource::<PipelineTiming>();
                let us = [
                    t.project_us,
                    t.clear_us,
                    t.terrain_us,
                    t.world_us,
                    t.shadow_us,
                    t.reflection_us,
                    t.resolve_us,
                    t.ripple_us,
                    t.matching_us,
                    t.output_us,
                    t.sprite_us,
                ];
                for (stage, us) in stages.iter_mut().zip(us) {
                    stage.push(us as f64 / 1000.0);
                }
            }
            let after = fixed_calculation();
            let within = totals.iter().filter(|&&t| t < BUDGET_MS).count();
            let stages = stages.map(|mut stage| format!("{:>5.2}", percentile(&mut stage, 50)));
            println!(
                "{row:<32} {:>6.2} {:>6.2} {:>6.2} {:>5.0}% | {} | {fixed:>5.1} {after:>5.1} | {hash:016x}",
                percentile(&mut totals, 50),
                percentile(&mut totals, 10),
                percentile(&mut totals, 95),
                within as f64 * 100.0 / totals.len() as f64,
                stages.join(" "),
            );
        }
    }
}
