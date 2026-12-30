//! Where players in the town of Numabe see its trains: `numabe_town.rs` compares their places
//! with C++, this looks at the pictures. `TRAIN_PICTURES=<dir>` writes the best ones.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::path::Path;

use asciicker_engine::maps::trains::Trains;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::glide::Layers;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::world::RuntimeWorld;
use bevy::prelude::*;
use image::{Rgb, RgbImage};

const TOWN: &str = "a3d/numabe_town/output.a3d";
/// A phone in portrait.
const SIZE: [u32; 2] = [48, 84];

#[test]
fn trains_can_be_seen_from_beside_the_track() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    if !assets.join(TOWN).is_file() {
        eprintln!("NOT RUN: {TOWN} is missing, see scripts/fetch_numabe.sh");
        return;
    }
    let mut world = scene::load_map(Some(TOWN));
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world.init_resource::<Layers>();
    let mut schedule = Schedule::default();
    schedule.add_systems(render_pipeline_system);
    let mut draw = |world: &mut World, clock: Option<f64>| {
        world.resource_scope(|world, trains: Mut<Trains>| {
            world.resource_scope(|world, meshes: Mut<MeshRegistry>| {
                let mut town = world.resource_mut::<RuntimeWorld>();
                match clock {
                    Some(clock) => trains.place(clock, &meshes, &mut town),
                    None => town.trains.clear(),
                }
            });
        });
        schedule.run(world);
        world.resource::<AsciiCellGrid>().clone()
    };

    let mut seen = Vec::new();
    for clock in (0..150).step_by(6).map(f64::from) {
        let cars = world.resource::<Trains>().cars_at(clock);
        let Some(&(_, car)) = cars.get(1) else {
            continue;
        };
        let across = [car[4], car[5]].map(|v| v / car[4].hypot(car[5]));
        for side in [-16.0, 16.0] {
            let pos = [0, 1].map(|i| (car[12 + i] + across[i] * side) as f32);
            for yaw in [0.0, 90.0, 180.0, 270.0] {
                scene::set_view(&mut world, pos, yaw, true, 0);
                let with = draw(&mut world, Some(clock));
                let without = draw(&mut world, None);
                let cells = (0..with.char_indices.len()).filter(|&i| {
                    (with.char_indices[i], with.bg_colors[i], with.fg_colors[i])
                        != (
                            without.char_indices[i],
                            without.bg_colors[i],
                            without.fg_colors[i],
                        )
                });
                seen.push((cells.count(), clock, pos, yaw, with));
            }
        }
    }
    seen.sort_by_key(|view| std::cmp::Reverse(view.0));
    for (i, (cells, clock, pos, yaw, grid)) in seen.iter().take(12).enumerate() {
        println!("{cells} cells of a train after {clock} s from {pos:?}, yaw {yaw}");
        if let Some(dir) = std::env::var_os("TRAIN_PICTURES") {
            save(grid, &Path::new(&dir).join(format!("best-{i:02}.png")));
        }
    }
    let good = seen.iter().filter(|view| view.0 > 200).count();
    println!("{good} of {} views show a train", seen.len());
    assert!(good > 10, "only {good} views show a train");
}

fn save(grid: &AsciiCellGrid, path: &Path) {
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/cp437_12x12.png");
    let font = image::open(font).expect("font").to_rgba8();
    let picture = RgbImage::from_fn(12 * SIZE[0], 12 * SIZE[1], |x, y| {
        let i = ((SIZE[1] - 1 - y / 12) * SIZE[0] + x / 12) as usize;
        let glyph = u32::from(grid.char_indices[i]) % 256;
        let pixel = font.get_pixel(glyph % 16 * 12 + x % 12, glyph / 16 * 12 + y % 12);
        let color = match pixel[0] > 127 {
            true => grid.fg_colors[i],
            false => grid.bg_colors[i],
        };
        Rgb([color[0], color[1], color[2]])
    });
    picture.save(path).expect("picture");
}
