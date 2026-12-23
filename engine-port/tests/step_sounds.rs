//! Walks over the map and compares every step, landing and jump that is heard with the
//! C++ CP437 runtime, which `scripts/cp437_reference/record_sounds.sh` has recorded.
//!
//! No movement pushes against a wall for long: there `Animate` strays from C++ within a
//! few steps, and with it the moments of the hops and landings.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use asciicker_engine::audio::{Foot, Sound, Surface, step_sounds, surface_below};
use asciicker_engine::character::equipment::SpriteReq;
use asciicker_engine::physics::step::{Surroundings, step};
use asciicker_engine::physics::{PhysicsIO, PhysicsState};
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;

const MOVES: &str = include_str!("golden/cp437_sounds/moves.txt");
const SOUNDS: &str = include_str!("golden/cp437_sounds/sounds.txt");
const STEP_US: u64 = 15_000;
const HEIGHT_SCALE: f32 = 16.0;
const WATER_Z: f32 = 55.0;

fn rows(text: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split(' ').collect())
}

fn number(field: &str) -> f32 {
    field.parse().expect("number")
}

/// What is heard in one step: volume, foot and surface, or only the volume of a jump.
type Heard = (usize, u16, Option<(Foot, Surface)>);

fn expected_sounds(name: &str) -> Vec<Heard> {
    rows(SOUNDS)
        .filter(|row| row[0] == name)
        .map(|row| {
            let step = (row[2] == "step").then(|| {
                let foot = [Foot::Next, Foot::Right, Foot::Left][number(row[4]) as usize];
                (foot, Surface::ALL[number(row[5]) as usize])
            });
            (number(row[1]) as usize, number(row[3]) as u16, step)
        })
        .collect()
}

#[test]
fn step_sounds_match_the_cp437_runtime() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let surroundings = Surroundings {
        terrain: world.resource::<RuntimeTerrain>(),
        world: world.resource::<RuntimeWorld>(),
        meshes: world.resource::<MeshRegistry>(),
    };
    let (world_radius, world_height) = SpriteReq::default().collision_dimensions();

    let mut failures = Vec::new();
    let mut same_surface = [0; 2];
    for movement in rows(MOVES) {
        let [x, y] = [number(movement[1]), number(movement[2])];
        let ground = surroundings.terrain.interpolate_height(x as f64, y as f64);
        let mut io = PhysicsIO {
            pos: [x, y, ground.expect("on terrain") as f32],
            water: WATER_Z / HEIGHT_SCALE,
            world_radius,
            world_height,
            ..Default::default()
        };
        let mut state = PhysicsState::standing();
        let mut heard: Vec<Heard> = Vec::new();
        let mut steps = 0;
        for part in movement[3].split(',') {
            let fields: Vec<f32> = part.split(':').map(number).collect();
            for i in 0..fields[0] as usize {
                [io.x_force, io.y_force] = [fields[1], fields[2]];
                io.jump = i == 0 && fields[3] != 0.0;
                steps += 1;
                let time_us = 1_000_000 + steps as u64 * STEP_US;
                let outcome = step(&mut state, &mut io, &surroundings, time_us);
                for cue in step_sounds(&outcome) {
                    let of_step = match cue.sound {
                        Sound::Step { foot, surface } => Some((foot, surface)),
                        _ => None,
                    };
                    heard.push((steps, cue.volume, of_step));
                    if let Some((foot, surface)) = of_step
                        && foot != Foot::Next
                    {
                        let [x, y, z] = io.pos;
                        let pos = [x, y, z * HEIGHT_SCALE];
                        let below = surface_below(&surroundings, pos, world_height, WATER_Z);
                        same_surface[(below == Some(surface)) as usize] += 1;
                    }
                }
            }
        }
        let expected = expected_sounds(movement[0]);
        let is_same = |(a, b): (&Heard, &Heard)| {
            // The volume follows the speed, whose last digits differ.
            a.0 == b.0 && a.1.abs_diff(b.1) <= 40 && a.2 == b.2
        };
        let is_first_off = heard.iter().zip(&expected).position(|pair| !is_same(pair));
        if let Some(i) = is_first_off {
            failures.push(format!(
                "{} sound {i}: {:?} instead of {:?}",
                movement[0], heard[i], expected[i]
            ));
        } else if heard.len() != expected.len() {
            failures.push(format!(
                "{}: {} sounds instead of {}",
                movement[0],
                heard.len(),
                expected.len()
            ));
        }
        println!("{}: {} sounds", movement[0], heard.len());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    // Others are heard on the surface below them. Where surfaces meet it may be another
    // one than that touched most.
    let [other, same] = same_surface;
    println!("surface below: {same} the same, {other} another");
    assert!(same > 4 * other);
}
