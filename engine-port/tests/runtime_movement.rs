//! Replays movements and compares every position with the C++ CP437 runtime.
//!
//! `golden/cp437_movement/moves.txt` describes the movements, `trace.txt` holds where
//! the original physics puts the character on the same map.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::collections::HashMap;
use std::path::Path;

use asciicker_engine::character::equipment::{Mount, SpriteReq};
use asciicker_engine::physics::step::{Surroundings, step};
use asciicker_engine::physics::{PhysicsIO, PhysicsState};
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;

const STEP_US: u64 = 15_000;
/// The runtime's clock when it recorded the movements.
const START_US: u64 = 1_000_000;
const HEIGHT_SCALE: f32 = 16.0;
const WATER_Z: f32 = 55.0;

fn read_table(name: &str) -> Vec<Vec<String>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/cp437_movement");
    let text = std::fs::read_to_string(dir.join(name)).expect(name);
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

fn number(field: &str) -> f32 {
    field.parse().expect("number")
}

#[test]
fn movements_match_the_cp437_runtime() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let surroundings = Surroundings {
        terrain: world.resource::<RuntimeTerrain>(),
        world: world.resource::<RuntimeWorld>(),
        meshes: world.resource::<MeshRegistry>(),
    };
    let expected: HashMap<(String, usize), Vec<f32>> = read_table("trace.txt")
        .into_iter()
        .map(|row| {
            let values = row[2..].iter().map(|v| number(v)).collect();
            ((row[0].clone(), row[1].parse().unwrap()), values)
        })
        .collect();

    let mut failures = Vec::new();
    let mut compared = 0;
    for movement in read_table("moves.txt") {
        let name = &movement[0];
        let mount = [Mount::None, Mount::Wolf, Mount::Bee][number(&movement[1]) as usize];
        let (world_radius, world_height) = SpriteReq {
            mount,
            ..Default::default()
        }
        .collision_dimensions();
        let [x, y] = [number(&movement[2]), number(&movement[3])];
        let ground = surroundings
            .terrain
            .interpolate_height(x as f64, y as f64)
            .expect("on terrain");
        let mut io = PhysicsIO {
            pos: [x, y, ground as f32],
            water: WATER_Z / HEIGHT_SCALE,
            world_radius,
            world_height,
            is_bee: mount == Mount::Bee,
            ..Default::default()
        };
        let mut state = PhysicsState::standing();

        let mut steps = 0;
        let mut worst = (0.0f32, 0);
        for part in movement[4].split(',') {
            let fields: Vec<f32> = part.split(':').map(number).collect();
            for i in 0..fields[0] as usize {
                [io.x_force, io.y_force] = [fields[1], fields[2]];
                io.jump = i == 0 && fields[3] != 0.0;
                steps += 1;
                let time_us = START_US + steps as u64 * STEP_US;
                step(&mut state, &mut io, &surroundings, time_us);

                let Some(row) = expected.get(&(name.clone(), steps)) else {
                    continue;
                };
                compared += 1;
                let vel = state.vel();
                // Heights in world units, so that all distances compare.
                let differences = [
                    io.pos[0] - row[0],
                    io.pos[1] - row[1],
                    io.pos[2] - row[2] / HEIGHT_SCALE,
                    vel[0] - row[3],
                    vel[1] - row[4],
                    (vel[2] - row[5]) / HEIGHT_SCALE,
                ];
                let off = differences.iter().fold(0.0f32, |max, d| max.max(d.abs()));
                if off > worst.0 {
                    worst = (off, steps);
                }
                let state_matches = (io.player_dir - row[6]).abs() < 0.1
                    && (io.player_stp - row[7] as i32).abs() <= 1
                    && io.grounded == (row[8] != 0.0);
                if off > 0.001 || !state_matches {
                    failures.push(format!(
                        "{name} {steps}: at {:?} moving {vel:?}, facing {}, walked {}, \
                         grounded {} instead of {row:?}",
                        [io.pos[0], io.pos[1], io.pos[2] * HEIGHT_SCALE],
                        io.player_dir,
                        io.player_stp,
                        io.grounded,
                    ));
                }
            }
        }
        println!("{name}: off by at most {} (step {})", worst.0, worst.1);
    }
    assert_eq!(compared, expected.len());
    let first = &failures[..failures.len().min(12)];
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        first.join("\n")
    );
}
