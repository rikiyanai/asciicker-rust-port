//! Plays the scenes that `scripts/cp437_reference/record_server.sh` has recorded on the port's map,
//! on its real terrain with its real meshes, and compares every message with the C++ server.
#![cfg(all(windows, target_env = "gnu"))]

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::server::testing;

#[test]
fn players_get_as_far_as_on_the_cp437_server() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let land = Arc::new(MapSurroundings::new(
        world.resource::<RuntimeTerrain>(),
        world.resource::<RuntimeWorld>(),
        world.resource::<MeshRegistry>(),
    ));
    for name in ["map_journey_1", "map_journey_2", "map_anything"] {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/cp437_server");
        let file = File::open(format!("{folder}/{name}.scene.gz")).expect("recording");
        let mut scene = Vec::new();
        flate2::read::GzDecoder::new(file)
            .read_to_end(&mut scene)
            .expect("recording");
        testing::replay(name, &scene, Some(land.clone()));
    }
}
