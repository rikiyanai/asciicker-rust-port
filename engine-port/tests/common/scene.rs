//! The real map with its meshes and sprites, ready for `render_pipeline_system`
//! without a window. Shared by `tests/runtime_parity.rs` and `benches/render_bench.rs`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::maps::load::Progress;
use asciicker_engine::maps::{self, MapChoice};
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::WaterConfig;
use asciicker_engine::render::assembly::{MeshRegistry, RuntimeMaterials};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::debug_cells::RenderDebugGrid;
use asciicker_engine::render::pipeline::PipelineTiming;
use asciicker_engine::render::sample_buffer::SampleBuffer;
use asciicker_engine::render::shape_vector::{
    ShapeVectorAlphabetRegistry, ShapeVectorConfig, ShapeVectorFrameStats, ShapeVectorMatcher,
};
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::SpriteQueue;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::terrain::shadow::{LIGHT_DIR, update_terrain_dark};
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;
use bevy::prelude::*;

/// C++ default water level in raw u16 height units (see `GamePlugin`).
const WATER_Z: f32 = 55.0;
/// C++ counts time in frames of this many microseconds.
const FRAME_US: u64 = 16_666;

/// Load every file with `extension` in `assets/<dir>`, keyed by file name.
fn load_all<T>(
    dir: &str,
    extension: &str,
    parse: impl Fn(&[u8]) -> T,
) -> impl Iterator<Item = (String, T)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(dir);
    let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let paths: Vec<PathBuf> = entries
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .collect();
    paths.into_iter().map(move |path| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        (name, parse(&bytes))
    })
}

/// The original map as the game shows it once everything is loaded.
#[allow(dead_code)]
pub fn load() -> World {
    load_map(None)
}

/// Any map, see `MapChoice`.
pub fn load_map(map: Option<&str>) -> World {
    let choice = MapChoice {
        map: map.map(str::to_string),
        ..Default::default()
    };
    let loaded = maps::load::load_map(&choice, &Progress::default()).expect("map");
    let mut sprites = SpriteRegistry::default();
    sprites.loaded.extend(load_all("sprites", "xp", |bytes| {
        SpriteAtlas::from_xp(&parse_xp(bytes).expect("sprite")).expect("sprite atlas")
    }));
    sprites.loaded.extend(loaded.sprites);

    let mut world = World::new();
    world.insert_resource(loaded.terrain);
    world.insert_resource(loaded.world);
    world.insert_resource(RuntimeMaterials(loaded.materials));
    world.insert_resource(loaded.meshes);
    world.insert_resource(loaded.trains);
    world.insert_resource(sprites);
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

/// `record.cpp` leaves the items out of the map, and with them their shadows.
#[allow(dead_code)]
pub fn remove_items(world: &mut World) {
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

/// Whether `assets/meshes` lacks meshes of the map. The repository tracks only some of
/// them (`*.akm` is ignored), and without the others nothing matches the runtime.
pub fn lacks_meshes(world: &World) -> bool {
    let loaded = &world.resource::<MeshRegistry>().loaded;
    let instances = &world.resource::<RuntimeWorld>().instances;
    let missing: BTreeSet<&str> = instances
        .iter()
        .filter_map(|instance| match instance {
            RuntimeInstance::Mesh { mesh_id, .. } => Some(mesh_id.as_str()),
            _ => None,
        })
        .filter(|mesh_id| !loaded.contains_key(*mesh_id))
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "NOT COMPARED with the runtime: assets/meshes lacks {missing:?}, see scripts/fetch_assets.sh"
        );
    }
    !missing.is_empty()
}

/// Look at the ground at `[x, y]`, `frame` frames after the start.
pub fn set_view(world: &mut World, [x, y]: [f32; 2], yaw: f32, perspective: bool, frame: u64) {
    let z = world
        .resource::<RuntimeTerrain>()
        .interpolate_height(x as f64, y as f64)
        .expect("view must be on terrain") as f32
        * HEIGHT_SCALE as f32;
    let config = world.resource::<RenderConfig>();
    let (dw, dh) = (config.sample_width() as f64, config.sample_height() as f64);
    let mut camera = world.resource_mut::<GameCamera>();
    camera.pos = [x, y, z];
    camera.yaw = yaw;
    camera.perspective = perspective;
    camera.update(dw, dh);
    camera.extract_frustum_planes(dw, dh);

    let elapsed = Duration::from_micros(frame * FRAME_US);
    world.resource_mut::<WaterConfig>().ripple_time = elapsed.as_secs_f32();
    let mut time = Time::<()>::default();
    // The reference frames were rendered with a clock that starts at one second.
    time.advance_to(Duration::from_secs(1) + elapsed);
    world.insert_resource(time);
    world.resource_mut::<SpriteQueue>().clear();
}
