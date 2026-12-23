//! Time of one 15 ms physics step on the real map.

#[path = "../tests/common/scene.rs"]
#[allow(dead_code)]
mod scene;

use asciicker_engine::physics::step::{Surroundings, step};
use asciicker_engine::physics::{PhysicsIO, PhysicsState};
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use criterion::{Criterion, criterion_group, criterion_main};

fn bench_walk(c: &mut Criterion) {
    let world = scene::load();
    let surroundings = Surroundings {
        terrain: world.resource::<RuntimeTerrain>(),
        world: world.resource::<RuntimeWorld>(),
        meshes: world.resource::<MeshRegistry>(),
    };
    c.bench_function("walk_60_steps", |b| {
        b.iter(|| {
            let mut state = PhysicsState::standing();
            let mut io = PhysicsIO {
                pos: [0.0, 15.0, 131.0 / 16.0],
                water: 55.0 / 16.0,
                world_radius: 4.0 / 3.0,
                world_height: 86.2,
                y_force: 1.0,
                ..Default::default()
            };
            for i in 0..60 {
                step(&mut state, &mut io, &surroundings, i * 15_000);
            }
            criterion::black_box(io.pos)
        });
    });
}

criterion_group!(benches, bench_walk);
criterion_main!(benches);
