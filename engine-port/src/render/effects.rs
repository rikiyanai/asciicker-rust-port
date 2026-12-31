//! Bolts, the rapture and health bars, drawn over the resolved cells before and after the
//! sprites. Ported from C++ `render_scene.cpp` and `render_hud_overlay.cpp`.

use asciicker_sim::rapture::beam::{self, CellKind};
use asciicker_sim::rapture::timeline;
use bevy::prelude::*;

use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, SPRITE_MASK_FULL};
use crate::render::camera::GameCamera;
use crate::render::glyph_coverage::average_glyph;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::sprite_blit::{
    Canvas, LIFT, ProjectedSprite, SPRITE_CELL_HEIGHT, SpriteRenderEntry,
};
use crate::render::types::AnsiCell;

/// Name of the saucer in the `SpriteRegistry`.
pub const SAUCER: &str = "ufo";

/// Rows between the anchor of a sprite and its health bar.
const BAR_ROW: i32 = 10;

// Keep the complete bar off the nameplate and body, including its end caps.
pub(super) fn bar_covers_focus(at: [i32; 2], focus: [i32; 2]) -> bool {
    let dx = (at[0] - focus[0]).abs();
    let row = at[1] + BAR_ROW - focus[1];
    ((-5..=0).contains(&row) && dx <= 14) || ((1..=9).contains(&row) && dx <= 6)
}

#[test]
fn bar_respects_name_and_body() {
    assert!(bar_covers_focus([32, 19], [20, 30]));
    assert!(bar_covers_focus([21, 25], [20, 30]));
    assert!(!bar_covers_focus([20, 30], [20, 30]));
    assert!(!bar_covers_focus([36, 19], [20, 30]));
}

/// Effects to draw this frame. Positions are world units with raw heights.
#[derive(Resource, Default)]
pub struct Effects {
    pub raptures: Vec<Rapture>,
    pub bolts: Vec<Bolt>,
}

/// The saucer and its beam over a dead player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rapture {
    /// Place of death.
    pub ground: [f32; 3],
    pub ticks_since_death: u32,
    pub seed: u32,
}

/// A bolt on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bolt {
    pub look: asciicker_sim::projectiles::ProjectileLook,
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Time since it was shot.
    pub elapsed_us: u64,
}

/// Column, row and raw height of the cell that shows a point. `None` behind the camera.
pub fn project_to_cell(camera: &GameCamera, [x, y, z]: [f32; 3]) -> Option<[i32; 3]> {
    let hc = HEIGHT_CELLS as f32;
    let [column, row] = camera.project_to_sample([x * hc, y * hc, z].map(f64::from))?;
    let height = match &camera.sphere_view {
        Some(view) => (view.project([x, y, z])?.1 + 0.5).floor() as i32,
        None => (z + 0.5).floor() as i32 + LIFT,
    };
    Some([(column - 1) >> 1, (row - 1) >> 1, height])
}

pub fn draw_bolt(canvas: &mut Canvas, camera: &GameCamera, bolt: &Bolt) {
    let look = bolt.look;
    let flight = look.flight(bolt.from, bolt.to);
    let lifetime = flight + look.after_us;
    let delay = look.delay_us.min(flight / 2);
    if bolt.elapsed_us < delay || bolt.elapsed_us >= lifetime {
        return;
    }
    let head = ((bolt.elapsed_us - delay) as f32 / (flight - delay).max(1) as f32).min(1.0);
    let tail = (head - look.tail_fraction).max(0.0);
    let project = |t: f32| {
        let point = |i: usize| bolt.from[i] + (bolt.to[i] - bolt.from[i]) * t;
        project_to_cell(camera, std::array::from_fn(point))
    };
    let (Some(tail), Some(head)) = (project(tail), project(head)) else {
        return;
    };
    let fade = 1.0 - bolt.elapsed_us as f32 / lifetime as f32;
    let head_color = f32::from(if fade > 0.45 {
        look.head_color
    } else {
        look.dim_head_color
    });
    // Color and glyph change along the bolt.
    let tail = (
        tail,
        [f32::from(look.tail_color), f32::from(look.tail_glyph)],
    );
    let head = (head, [head_color, f32::from(look.head_glyph)]);

    // Steps along the longer axis, rounding the other one.
    let [dx, dy] = [0, 1].map(|i| (head.0[i] - tail.0[i]).abs());
    if dx == 0 && dy == 0 {
        return;
    }
    let (along, across, middle) = if dx >= dy { (0, 1, 0.5) } else { (1, 0, 0.0) };
    let (start, end) = if tail.0[along] > head.0[along] {
        (head, tail)
    } else {
        (tail, head)
    };
    let delta = [0, 1, 2].map(|i| (end.0[i] - start.0[i]) as f32);
    let n = 1.0 / delta[along];
    let size = canvas.size();
    for i in start.0[along].max(0)..end.0[along].min(size[along]) {
        let a = (i - start.0[along]) as f32 + middle;
        let mut cell = [i; 2];
        cell[across] = (a * delta[across] * n + start.0[across] as f32 + 0.5).floor() as i32;
        let height = a * delta[2] * n + start.0[2] as f32;
        if canvas.contains(cell) && canvas.is_visible(cell, height) {
            let [fg, glyph] = [0, 1].map(|v| start.1[v] + a * n * (end.1[v] - start.1[v]));
            let glyph_progress = if look.head_glyph == look.tail_glyph {
                1.0
            } else {
                (glyph - f32::from(look.tail_glyph))
                    / (f32::from(look.head_glyph) - f32::from(look.tail_glyph))
            };
            canvas.set(
                cell,
                AnsiCell {
                    fg: fg as u8,
                    bk: if look.background == 255 {
                        canvas.cell(cell).bk
                    } else {
                        look.background
                    },
                    gl: if look.interpolate_glyphs {
                        glyph as u8
                    } else if glyph_progress > 0.7 {
                        look.head_glyph
                    } else {
                        look.tail_glyph
                    },
                    spare: 0,
                },
            );
        }
    }
}

/// Light the beam. `before_sprites` are the cells without any sprites.
pub fn draw_beam(
    canvas: &mut Canvas,
    camera: &GameCamera,
    rapture: &Rapture,
    before_sprites: &[AnsiCell],
) {
    let state = timeline::eval(rapture.ticks_since_death);
    if state.beam_length <= 0.0 {
        return;
    }
    let [x, y, z] = rapture.ground;
    let hull = [x, y, timeline::ufo_z(z, &state)];
    let (Some(ground), Some(hull)) = (
        project_to_cell(camera, rapture.ground),
        project_to_cell(camera, hull),
    ) else {
        return;
    };
    let rows = hull[1] - ground[1];
    let ground_height = ground[2] as f32;
    // Only those on the canvas: close to the plane of the eye there would be very many.
    let top = hull[1] - 1;
    let first = (top - canvas.size()[1] + 1).max(0);
    for row in first..=beam::max_row(rows).min(top) {
        let y = top - row;
        let rise = (hull[2] - ground[2]) as f32 * (y - ground[1]) as f32 / rows as f32;
        let axis_height = (ground_height + rise).max(ground_height);
        let half_width = beam::half_width(row, rows);
        let reach = beam::row_reach(row, rows);
        for dx in -reach..=reach {
            let at = [ground[0] + dx, y];
            if !canvas.contains(at) {
                continue;
            }
            let Some(light) = beam::cell_at(
                dx,
                row,
                rows,
                state.beam_length,
                rapture.ticks_since_death,
                rapture.seed,
            ) else {
                continue;
            };
            let mut height = axis_height + HEIGHT_SCALE as f32;
            if !matches!(light.kind, CellKind::Glow | CellKind::Ring) {
                // The front of the round cone is nearer than its axis.
                let depth = half_width * half_width - (dx * dx) as f32;
                height += 6.0 * depth.max(0.0).sqrt();
            }
            if !canvas.is_visible(at, height) {
                continue;
            }
            let cell = canvas.cell(at);
            let before = &before_sprites[canvas.index(at)];
            let is_sprite = [before.gl, before.fg, before.bk] != [cell.gl, cell.fg, cell.bk];
            let [gl, fg, bk] = beam::shade(
                [cell.gl, cell.fg, cell.bk],
                average_glyph(&cell, SPRITE_MASK_FULL),
                light,
                is_sprite,
            );
            canvas.set(at, AnsiCell { gl, fg, bk, ..cell });
        }
    }
}

pub fn draw_saucer(
    canvas: &mut Canvas,
    camera: &GameCamera,
    rapture: &Rapture,
    saucer: &SpriteAtlas,
    water: f32,
) {
    let state = timeline::eval(rapture.ticks_since_death);
    if !state.ufo_visible {
        return;
    }
    let [x, y, z] = rapture.ground;
    let entry = SpriteRenderEntry {
        pos: [x, y, timeline::ufo_z(z, &state)],
        yaw: camera.yaw,
        frame: timeline::ufo_frame(rapture.ticks_since_death, saucer.anims[0] as u32) as usize,
        is_character: true,
        ..default()
    };
    if let Some(sprite) = ProjectedSprite::new(&entry, saucer, camera, None) {
        sprite.blit(canvas, water);
    }
}

/// Draw the health bar of a sprite, if it has one.
pub fn draw_health_bar(canvas: &mut Canvas, sprite: &ProjectedSprite) {
    let (Some([hp, max_hp]), false) = (sprite.health, sprite.is_reflection) else {
        return;
    };
    let height = BAR_ROW as f32 * SPRITE_CELL_HEIGHT + sprite.height as f32;
    for i in 0..5 {
        let at = [sprite.cell[0] - 2 + i, sprite.cell[1] + BAR_ROW];
        if !canvas.contains(at) || !canvas.is_any_quadrant_visible(at, height) {
            continue;
        }
        // Each cell stands for a fifth of the health.
        let gl = match 10 * hp - 2 * i * max_hp {
            rest if rest > max_hp => 219,
            rest if rest > 0 => 221,
            _ => b' ',
        };
        canvas.set(
            at,
            AnsiCell {
                fg: 196,
                bk: 124,
                gl,
                spare: 0,
            },
        );
    }
}
