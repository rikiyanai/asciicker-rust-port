//! End-to-end CPU render pipeline benchmark (REND-10).
//!
//! Runs the real `render_pipeline_system` headlessly (no window, no GPU) on the
//! real `ORIGINALGAMEgame_map_y8.a3d` map and reports per-stage timings from
//! `PipelineTiming`, for each of the three render modes.
//!
//! ```bash
//! cargo bench --bench render_bench              # all scenes and modes
//! cargo bench --bench render_bench -- combined  # only rows containing "combined"
//! ```
//!
//! Every row also prints a hash of the final cell grid over one 30-frame orbit.
//! The hash is NOT a correctness baseline (see R14-SYNTH-BAN in
//! `tests/golden_pipeline.rs`). It only shows whether two builds on the same
//! machine produce the same output, i.e. whether an optimization changed pixels.

use std::path::{Path, PathBuf};
use std::time::Instant;

use asciicker_engine::asset_loader::a3d_terrain::{parse_material_section, parse_terrain_section};
use asciicker_engine::asset_loader::a3d_world::parse_world_section;
use asciicker_engine::asset_loader::akm_mesh::parse_akm;
use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::WaterConfig;
use asciicker_engine::render::assembly::{MeshRegistry, RuntimeMaterials, convert_material_table};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::debug_cells::RenderDebugGrid;
use asciicker_engine::render::pipeline::{PipelineTiming, render_pipeline_system};
use asciicker_engine::render::sample_buffer::SampleBuffer;
use asciicker_engine::render::shape_vector::{
    ShapeVectorAlphabetRegistry, ShapeVectorConfig, ShapeVectorFrameStats, ShapeVectorMatcher,
    ShapeVectorMode,
};
use asciicker_engine::render::sprite_blit::SpriteQueue;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::terrain::shadow::{default_light_dir, update_terrain_dark};
use asciicker_engine::world::RuntimeWorld;
use bevy::app::TaskPoolOptions;
use bevy::prelude::*;

const ORBIT_FRAMES: usize = 30;
const MEASURED_ORBITS: usize = 1;
/// C++ default water level in raw u16 height units (see `GamePlugin`).
const WATER_Z: f32 = 55.0;
/// 60 fps frame budget in milliseconds.
const BUDGET_MS: f64 = 1000.0 / 60.0;

/// Camera positions (x, y); z is taken from the terrain height at that point.
const SCENES: [(&str, [f32; 2]); 1] = [("spawn", [0.0, 15.0])];

const MODES: [ShapeVectorMode; 3] = [
    ShapeVectorMode::OriginalOnly,
    ShapeVectorMode::Combined,
    ShapeVectorMode::HarriPriority,
];

fn load_meshes(dir: &Path) -> MeshRegistry {
    let mut registry = MeshRegistry::default();
    for entry in std::fs::read_dir(dir).expect("read assets/meshes") {
        let path = entry.expect("mesh dir entry").path();
        if path.extension().is_some_and(|ext| ext == "akm") {
            let text = std::fs::read_to_string(&path).expect("read mesh");
            let mesh = parse_akm(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            registry.loaded.insert(name, mesh);
        }
    }
    registry
}

fn build_world() -> World {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = manifest.join("../ORIGINALGAMEgame_map_y8.a3d");
    let bytes = std::fs::read(&map).unwrap_or_else(|e| panic!("{}: {e}", map.display()));
    let (terrain, t_len) = parse_terrain_section(&bytes).expect("terrain section");
    let (materials, m_len) = parse_material_section(&bytes[t_len..]).expect("material section");
    let world_data = parse_world_section(&bytes[t_len + m_len..]).expect("world section");

    let mut terrain = RuntimeTerrain::build_from_parsed(&terrain);
    update_terrain_dark(&mut terrain, default_light_dir());

    let mut world = World::new();
    world.insert_resource(terrain);
    let meshes = load_meshes(&manifest.join("assets/meshes"));
    let mut runtime_world = RuntimeWorld::build_from_parsed(&world_data, None);
    runtime_world.fit_mesh_bounds(&meshes.loaded);
    world.insert_resource(runtime_world);
    world.insert_resource(RuntimeMaterials(convert_material_table(&materials)));
    world.insert_resource(meshes);
    world.insert_resource(WaterConfig {
        water_z: WATER_Z,
        ripple_time: 0.0,
    });
    world.init_resource::<RenderConfig>();
    world.init_resource::<SampleBuffer>();
    world.init_resource::<AsciiCellGrid>();
    world.init_resource::<GameCamera>();
    world.init_resource::<SpriteQueue>();
    world.init_resource::<PipelineTiming>();
    world.init_resource::<RenderDebugGrid>();
    world.init_resource::<ShapeVectorConfig>();
    world.init_resource::<ShapeVectorAlphabetRegistry>();
    world.init_resource::<ShapeVectorFrameStats>();
    world.insert_resource(ShapeVectorMatcher::new_default());
    world
}

/// Place the camera for one frame of a 360-degree orbit around `[x, y]`.
fn set_frame(world: &mut World, [x, y]: [f32; 2], frame: usize) {
    let z = world
        .resource::<RuntimeTerrain>()
        .interpolate_height(x as f64, y as f64)
        .expect("scene must be on terrain") as f32
        * HEIGHT_SCALE as f32;
    let config = world.resource::<RenderConfig>();
    let (dw, dh) = (config.sample_width() as f64, config.sample_height() as f64);
    let mut camera = world.resource_mut::<GameCamera>();
    camera.pos = [x, y, z];
    camera.yaw = 45.0 + 360.0 * frame as f32 / ORBIT_FRAMES as f32;
    camera.update(dw, dh);
    camera.extract_frustum_planes(dw, dh);
    world.resource_mut::<WaterConfig>().ripple_time = frame as f32 / 60.0;
    world.resource_mut::<SpriteQueue>().clear();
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
    TaskPoolOptions::default().create_default_pools();
    let mut world = build_world();
    let mut schedule = Schedule::default();
    schedule.add_systems(render_pipeline_system);

    println!(
        "{:<24} {:>7} {:>7} {:>7} | {:>7} {:>7} {:>7} {:>7} {:>7} | {:>6} | output hash",
        "scene/mode (ms)",
        "median",
        "p95",
        "max",
        "terrain",
        "world",
        "shadow",
        "reflect",
        "resolve",
        "<16.7",
    );

    for (scene, pos) in SCENES {
        for mode in MODES {
            let row = format!("{scene}/{}", mode.as_str());
            if filter.as_ref().is_some_and(|f| !row.contains(f.as_str())) {
                continue;
            }
            world.resource_mut::<ShapeVectorConfig>().mode = mode;
            // Glyph cache contents affect output, so start every row cold.
            world.resource_mut::<ShapeVectorMatcher>().clear_cache();

            // Warm-up orbit doubles as the output-hash orbit.
            let mut hash = 0xcbf2_9ce4_8422_2325;
            for frame in 0..ORBIT_FRAMES {
                set_frame(&mut world, pos, frame);
                schedule.run(&mut world);
                hash_frame(&mut hash, &world);
            }

            let mut totals = Vec::with_capacity(ORBIT_FRAMES * MEASURED_ORBITS);
            let mut stages = [0u64; 5];
            for i in 0..ORBIT_FRAMES * MEASURED_ORBITS {
                set_frame(&mut world, pos, i % ORBIT_FRAMES);
                let start = Instant::now();
                schedule.run(&mut world);
                totals.push(start.elapsed().as_secs_f64() * 1000.0);
                let t = world.resource::<PipelineTiming>();
                let us = [
                    t.terrain_us,
                    t.world_us,
                    t.shadow_us,
                    t.reflection_us,
                    t.resolve_us,
                ];
                for (sum, us) in stages.iter_mut().zip(us) {
                    *sum += us;
                }
            }
            totals.sort_by(f64::total_cmp);
            let n = totals.len();
            let within = totals.iter().filter(|&&t| t < BUDGET_MS).count();
            let mean = stages.map(|us| us as f64 / 1000.0 / n as f64);
            println!(
                "{row:<24} {:>7.2} {:>7.2} {:>7.2} | {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>7.2} | {:>5.0}% | {hash:016x}",
                totals[n / 2],
                totals[n * 95 / 100],
                totals[n - 1],
                mean[0],
                mean[1],
                mean[2],
                mean[3],
                mean[4],
                within as f64 * 100.0 / n as f64,
            );
        }
    }
}
