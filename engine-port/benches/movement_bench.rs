//! How long the server takes to move everyone on the real map.
//!
//! ```bash
//! cargo bench --bench movement_bench
//! ```

#[path = "../tests/common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::time::Instant;

use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::movement::{
    Actor, Mount, MoveInput, STEP_US, STEPS_PER_TICK, StepWorld, Surroundings,
};

/// Players and NPCs of a full server.
const ACTORS: usize = 178;
const TICKS: usize = 300;
const WATER: f32 = 55.0;

fn main() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let start = Instant::now();
    let terrain = world.resource::<RuntimeTerrain>();
    let map = MapSurroundings::new(
        terrain,
        world.resource::<RuntimeWorld>(),
        world.resource::<MeshRegistry>(),
    );
    println!("copying the map took {:.1?}", start.elapsed());

    let mut land = Vec::new();
    terrain.for_each_patch(|patch| {
        if patch.lo as f32 > WATER {
            land.push([patch.x, patch.y].map(|p| p as f32 * 8.0 + 4.0));
        }
    });
    let starts: Vec<Actor> = (0..ACTORS)
        .map(|i| land[i * land.len() / ACTORS])
        .map(|[x, y]| Actor::standing([x, y, map.terrain_height(x, y).expect("on terrain")]))
        .collect();

    for (name, force) in [("everyone walks", 1.0), ("everyone rests", 0.0)] {
        let mut actors = starts.clone();
        let mut times = Vec::with_capacity(TICKS);
        let mut full_steps = 0;
        for tick in 0..TICKS {
            let start = Instant::now();
            for sub_step in 0..STEPS_PER_TICK {
                let steps = tick as u64 * STEPS_PER_TICK as u64 + sub_step as u64;
                let world = StepWorld {
                    map: &map,
                    blocks: &[],
                    sphere: None,
                    water: WATER,
                    time_us: steps * STEP_US,
                };
                for (i, actor) in actors.iter_mut().enumerate() {
                    let input = MoveInput {
                        force: [0.0, force, 0.0],
                        // Turn now and then, so that nobody ends at a wall for good.
                        yaw: ((i * 40 + tick / 50 * 100) % 360) as f32 - 180.0,
                        ..Default::default()
                    };
                    full_steps += actor.step_player(&input, Mount::None, &world) as usize;
                }
            }
            times.push(start.elapsed().as_secs_f64() * 1e6);
        }
        let total: f64 = times.iter().sum();
        times.sort_by(f64::total_cmp);
        println!(
            "{name}: {ACTORS} actors take {:.0} us per tick (median, 95%: {:.0}, worst: {:.0}), \
             {full_steps} full steps, {:.2} us each",
            times[TICKS / 2],
            times[TICKS * 95 / 100],
            times[TICKS - 1],
            total / full_steps as f64,
        );
    }
}
