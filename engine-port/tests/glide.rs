//! What a window shows of a slow walk: the ground moves by single pixels, evenly, and the player
//! stays in place. Measured in the pictures, as in a recording of a phone.
//!
//! `GLIDE_PICTURES=<dir>` writes the pictures of the first walk.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::path::Path;

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::glide::{Layer, Layers};
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use bevy::prelude::*;
use image::{Rgb, RgbImage, RgbaImage};

/// Those of an iPhone in portrait, with cells of 8 CSS pixels.
const SIZE: [u32; 2] = [48, 84];
const FONT: i32 = 24;

struct Walk {
    world: World,
    schedule: Schedule,
    font: RgbaImage,
}

/// One picture and the camera that it was made for.
struct Shot {
    pixels: Vec<[u8; 3]>,
    camera: GameCamera,
    /// Cells of the player and by how much they are moved.
    player: Vec<(usize, [f32; 2])>,
}

impl Walk {
    fn new(glides: bool) -> Self {
        let mut world = scene::load();
        world.insert_resource(RenderConfig {
            ascii_width: SIZE[0],
            ascii_height: SIZE[1],
        });
        world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
        world.insert_resource(Layers {
            is_on: glides,
            ..default()
        });
        world.resource_mut::<GameCamera>().glides = glides;
        let mut schedule = Schedule::default();
        schedule.add_systems(render_pipeline_system);
        let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/cp437_12x12.png");
        Self {
            world,
            schedule,
            font: image::open(font).expect("font").to_rgba8(),
        }
    }

    fn shoot(&mut self, pos: [f32; 2], yaw: f32, perspective: bool) -> Shot {
        scene::set_view(&mut self.world, pos, yaw, perspective, 0);
        let mut camera = self.world.resource::<GameCamera>().clone();
        self.world
            .resource_mut::<SpriteQueue>()
            .push(SpriteRenderEntry {
                sprite_name: "player-0000.xp".into(),
                pos: camera.pos,
                is_character: true,
                ..default()
            });
        self.schedule.run(&mut self.world);
        let layers = self.world.resource::<Layers>();
        let grid = self.world.resource::<AsciiCellGrid>();
        let font = &self.font;
        let pixels = layers.compose(grid, FONT, |grid, i, [x, y]| {
            let glyph = u32::from(grid.char_indices[i]) % 256;
            let [x, y] = [x, y].map(|v| v as u32 / 2);
            let pixel = font.get_pixel(glyph % 16 * 12 + x, glyph / 16 * 12 + y);
            let is_set = pixel[0].min(pixel[3]) > 127;
            let color = if is_set {
                grid.fg_colors[i]
            } else {
                grid.bg_colors[i]
            };
            [color[0], color[1], color[2]]
        });
        let player = layers.cells.iter().enumerate();
        let player = player.filter_map(|(i, layer)| match layer {
            Layer::Moving(moved) => Some((i, *moved)),
            _ => None,
        });
        // Where the camera is, without snapping to cells.
        (camera.add[0], camera.add[1]) = (camera.view_tm[12], camera.view_tm[13]);
        Shot {
            pixels,
            player: player.collect(),
            camera,
        }
    }
}

/// By how many pixels to the right and down the ground of `a` is found in `b` around a place, and
/// how much it differs there.
fn moved(a: &Shot, b: &Shot, center: [i32; 2]) -> ([i32; 2], f32) {
    const REACH: i32 = 9;
    let width = SIZE[0] as i32 * FONT;
    let at = |shot: &Shot, x: i32, y: i32| shot.pixels[(y * width + x) as usize];
    let difference = |[dx, dy]: [i32; 2], step: usize| {
        let (mut sum, mut count) = (0, 0);
        for y in (-120..120).step_by(step) {
            for x in (-120..120).step_by(step) {
                let [x, y] = [center[0] + x, center[1] + y];
                let (from, to) = (at(a, x, y), at(b, x + dx, y + dy));
                sum += (0..3)
                    .map(|i| u32::from(from[i].abs_diff(to[i])))
                    .sum::<u32>();
                count += 3;
            }
        }
        sum as f32 / count as f32
    };
    let ways = (-REACH..=REACH).flat_map(|y| (-REACH..=REACH).map(move |x| [x, y]));
    let best = ways.min_by(|&a, &b| {
        let length = |[x, y]: [i32; 2]| x * x + y * y;
        difference(a, 9)
            .total_cmp(&difference(b, 9))
            .then(length(a).cmp(&length(b)))
    });
    let best = best.unwrap();
    (best, difference(best, 3))
}

/// Pixels to the right and down that a point of the ground goes from one picture to another.
fn expected(a: &GameCamera, b: &GameCamera, center: [i32; 2]) -> [f32; 2] {
    let level = f64::from(a.pos[2]);
    // The point of the ground that is in the middle of the place, found step by step.
    let wanted = [
        center[0] as f32 / FONT as f32 * 2.0 + 2.0,
        (SIZE[1] as f32 - center[1] as f32 / FONT as f32) * 2.0 + 2.0,
    ];
    let point = |[x, y]: [f64; 2]| [x * 8.0, y * 8.0, level];
    let mut place = [f64::from(a.pos[0]), f64::from(a.pos[1])];
    for _ in 0..50 {
        let seen = |place| a.project_point(point(place)).unwrap();
        let [now, right, up] = [
            seen(place),
            seen([place[0] + 0.5, place[1]]),
            seen([place[0], place[1] + 0.5]),
        ];
        let [a, b] = [0, 1].map(|i| f64::from(right[i] - now[i]) * 2.0);
        let [c, d] = [0, 1].map(|i| f64::from(up[i] - now[i]) * 2.0);
        let miss = [0, 1].map(|i| f64::from(wanted[i] - now[i]));
        let determinant = a * d - b * c;
        place[0] += (miss[0] * d - miss[1] * c) / determinant;
        place[1] += (miss[1] * a - miss[0] * b) / determinant;
    }
    let from = a.project_point(point(place)).unwrap();
    let to = b.project_point(point(place)).unwrap();
    let pixels = FONT as f32 / 2.0;
    [(to[0] - from[0]) * pixels, (from[1] - to[1]) * pixels]
}

fn save(shot: &Shot, path: &Path) {
    let [width, height] = SIZE.map(|cells| cells * FONT as u32);
    let picture = RgbImage::from_fn(width, height, |x, y| {
        Rgb(shot.pixels[(y * width + x) as usize])
    });
    picture.save(path).expect("picture");
}

/// Where the player of the recording was, on level ground beside the way.
const PLACES: [[i32; 2]; 3] = [[250, 400], [900, 1000], [300, 1600]];

/// Returns in how many pictures the ground is drawn anew.
fn walk(perspective: bool, yaw: f32, way: [f32; 2], name: &str) -> usize {
    walk_zoomed(1.0, perspective, yaw, way, name)
}

fn walk_zoomed(zoom: f32, perspective: bool, yaw: f32, way: [f32; 2], name: &str) -> usize {
    let mut walk = Walk::new(true);
    walk.world.resource_mut::<GameCamera>().zoom = zoom;
    let at = |frame: u32| [0, 1].map(|i| [29.43, 51.82][i] + way[i] * frame as f32);
    let shots: Vec<Shot> = (0..16)
        .map(|frame| walk.shoot(at(frame), yaw, perspective))
        .collect();
    if let Some(dir) = std::env::var_os("GLIDE_PICTURES") {
        for (i, shot) in shots.iter().enumerate() {
            save(shot, &Path::new(&dir).join(format!("{name}-{i:02}.png")));
        }
    }
    let mut failures = Vec::new();
    let mut drawn_anew = 0;
    for (i, pair) in shots.windows(2).enumerate() {
        let seen = PLACES.map(|place| moved(&pair[0], &pair[1], place));
        if perspective && seen.iter().any(|&(_, difference)| difference > 6.0) {
            drawn_anew += 1;
        } else {
            for (place, ([x, y], difference)) in PLACES.into_iter().zip(seen) {
                let wanted = expected(&pair[0].camera, &pair[1].camera, place);
                let miss = (x as f32 - wanted[0])
                    .abs()
                    .max((y as f32 - wanted[1]).abs());
                println!(
                    "{name} {i} {place:?}: {x} {y} of {wanted:.1?}, differs by {difference:.1}"
                );
                // Both pictures are rounded to pixels. What is seen anew changes some glyphs.
                if miss > 1.6 || difference > 6.0 {
                    failures.push(format!(
                        "{i} {place:?}: moved by {x}, {y} instead of {wanted:?}, differs by {difference}"
                    ));
                }
            }
        }
        let player = &shots[i + 1].player;
        assert!(!player.is_empty(), "no player");
        let is_same = shots[0].player.len() == player.len()
            && shots[0].player.iter().zip(player).all(|(a, b)| {
                a.0 == b.0 && (0..2).all(|axis| (a.1[axis] - b.1[axis]).abs() < 0.02)
            });
        assert!(is_same, "the player moves in picture {}", i + 1);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drawn_anew
}

/// About 1.3 units a second at 30 pictures a second, as in the recording.
#[test]
fn a_slow_walk_moves_the_picture_evenly() {
    walk(false, 45.0, [-0.034, 0.079], "parallel");
}

/// With perspective the ground looks a little different from each place, so that its glyphs change
/// after each cell of the way, but no longer in every picture.
#[test]
fn a_slow_walk_moves_the_picture_evenly_with_perspective() {
    let drawn_anew = walk(true, 45.0, [-0.034, 0.079], "perspective");
    assert!(drawn_anew <= 3, "{drawn_anew} of 15 pictures");
}

/// So does a fast one, with twenty pictures a second.
#[test]
fn a_fast_walk_moves_the_picture_evenly() {
    walk(false, 20.0, [0.12, 0.21], "fast");
}

/// Nor does it matter how far ZOOM OUT of the menu has gone.
#[test]
fn a_walk_seen_from_far_moves_the_picture_evenly() {
    walk_zoomed(0.512, false, 45.0, [-0.068, 0.158], "far");
}

#[test]
fn a_walk_seen_from_near_moves_the_picture_evenly() {
    walk_zoomed(1.5625, false, 45.0, [-0.022, 0.05], "near");
}

/// The grid is what it was, also while the window glides over it.
#[test]
fn the_grid_of_a_parallel_view_stays_as_in_cpp() {
    let mut pictures = [false, true].map(|glides| {
        let mut walk = Walk::new(glides);
        let mut grids = Vec::new();
        for frame in 0..4 {
            walk.shoot([29.4 + frame as f32 * 0.4, 51.8], 45.0, false);
            let grid = walk.world.resource::<AsciiCellGrid>();
            grids.push((grid.char_indices.clone(), grid.bg_colors.clone()));
        }
        grids
    });
    // The player and what is around them is drawn on other cells.
    let around = |i: usize| {
        let [x, y] = [i % SIZE[0] as usize, i / SIZE[0] as usize];
        (16..32).contains(&x) && (32..56).contains(&y)
    };
    let [after, before] = [pictures[1].split_off(0), pictures[0].split_off(0)];
    for (frame, (a, b)) in after.iter().zip(&before).enumerate() {
        let differing =
            (0..a.0.len()).filter(|&i| !around(i) && (a.0[i], a.1[i]) != (b.0[i], b.1[i]));
        assert_eq!(differing.count(), 0, "picture {frame}");
    }
}
