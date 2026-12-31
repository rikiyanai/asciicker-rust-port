//! Sprites, drawn over the resolved cells from the farthest to the nearest.
//! Ported from C++ `render_sprite_blit.cpp`.

use std::sync::Arc;

use asciicker_sim::rapture::timeline;
use bevy::prelude::*;

use crate::actors::rig::{self, Pose};
use crate::asset_loader::constants::{
    HEIGHT_CELLS, HEIGHT_SCALE, SPRITE_MASK_FULL, SPRITE_MASK_LEFT, SPRITE_MASK_LOWER,
    SPRITE_MASK_RIGHT, SPRITE_MASK_UPPER, SPRITE_SWOOSH_INDEX, SPRITE_TRANSPARENT_INDEX,
};
use crate::render::camera::{COS30, GameCamera};
use crate::render::glyph_coverage::{average_glyph, lighten_color};
use crate::render::sample_buffer::{Sample, SampleBuffer};
use crate::render::spherical::flipped_glyph;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::types::AnsiCell;

const FULL_BLOCK: u8 = 219;
const LOWER_HALF: u8 = 220;
const LEFT_HALF: u8 = 221;
const RIGHT_HALF: u8 = 222;
const UPPER_HALF: u8 = 223;

/// Perspective views hide sprites farther or nearer than this factor of the focal
/// distance, except characters.
const MAX_SCALE: f32 = 1.33;

/// Raw height covered by one row of sprite cells.
pub const SPRITE_CELL_HEIGHT: f32 =
    (HEIGHT_SCALE as f64 / (COS30 * HEIGHT_CELLS as f64 * 0.375)) as f32;

/// Raw height of the seat in the sheets of riders.
const SEAT_HEIGHT: f32 = 4.5 * SPRITE_CELL_HEIGHT;

/// Sprites stand this much above their position (raw height).
pub const LIFT: i32 = HEIGHT_SCALE as i32 / 2;

/// A sprite to draw this frame.
#[derive(Debug, Clone, Default)]
pub struct SpriteRenderEntry {
    /// Name in the `SpriteRegistry`.
    pub sprite_name: String,
    /// World position. The height is raw, as in the terrain.
    pub pos: [f32; 3],
    /// Facing in degrees: 0 = south, 90 = east.
    pub yaw: f32,
    pub anim: usize,
    pub frame: usize,
    /// Characters are drawn at any distance.
    pub is_character: bool,
    /// Local, non-dissolving actor whose visible ink survives NPC crossings.
    pub local_body: bool,
    pub npc: bool,
    /// How far the body has dissolved in the beam of a saucer.
    pub dissolve: u8,
    /// Health and its maximum, to show in a bar.
    pub health: Option<[i32; 2]>,
    /// A creature that is drawn at the same place. The sprite, if there is one, sits on it.
    pub creature: Option<Arc<Pose>>,
}

impl SpriteRenderEntry {
    /// Where the anchor of the sprite is.
    fn anchor(&self) -> [f32; 3] {
        match &self.creature {
            Some(pose) => {
                let [x, y, z] = rig::to_world(&pose.creature.figure, pose.saddle);
                [x, y, z - SEAT_HEIGHT]
            }
            None => self.pos,
        }
    }
}

/// Sprites to draw this frame. Filled with actors and items in
/// PostUpdate and with the world's sprites by `render_pipeline_system`, which drains it.
#[derive(Resource, Default)]
pub struct SpriteQueue {
    entries: Vec<SpriteRenderEntry>,
}

impl SpriteQueue {
    pub fn push(&mut self, entry: SpriteRenderEntry) {
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[SpriteRenderEntry] {
        &self.entries
    }

    pub fn drain(&mut self) -> std::vec::Drain<'_, SpriteRenderEntry> {
        self.entries.drain(..)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// The cells of a frame and the samples they were resolved from.
pub struct Canvas<'a> {
    pub cells: &'a mut [AnsiCell],
    /// Columns in `cells`.
    pub width: usize,
    pub samples: &'a mut SampleBuffer,
    /// Indices of the cells that have been drawn on.
    pub drawn: Vec<usize>,
}

impl Canvas<'_> {
    /// Columns and rows.
    pub fn size(&self) -> [i32; 2] {
        [self.width, self.cells.len() / self.width].map(|v| v as i32)
    }

    pub fn contains(&self, [x, y]: [i32; 2]) -> bool {
        let [width, height] = self.size();
        (0..width).contains(&x) && (0..height).contains(&y)
    }

    pub fn index(&self, [x, y]: [i32; 2]) -> usize {
        y as usize * self.width + x as usize
    }

    pub fn cell(&self, at: [i32; 2]) -> AnsiCell {
        self.cells[self.index(at)]
    }

    pub fn set(&mut self, at: [i32; 2], cell: AnsiCell) {
        let index = self.index(at);
        self.cells[index] = cell;
        self.drawn.push(index);
    }

    /// The samples of a cell: lower left, lower right, upper left, upper right.
    pub fn quadrants(&self, [x, y]: [i32; 2]) -> [usize; 4] {
        let stride = self.samples.width as usize;
        let first = (2 + 2 * x as usize) + (2 + 2 * y as usize) * stride;
        [first, first + 1, first + stride, first + stride + 1]
    }

    /// Whether something at `height` is not hidden in the lower left of the cell.
    pub fn is_visible(&self, at: [i32; 2], height: f32) -> bool {
        self.samples.samples[self.quadrants(at)[0]].depth_test_ro(height)
    }

    pub fn is_any_quadrant_visible(&self, at: [i32; 2], height: f32) -> bool {
        let quadrants = self.quadrants(at);
        quadrants
            .iter()
            .any(|&i| self.samples.samples[i].depth_test_ro(height))
    }
}

/// A sprite, or its reflection, projected to the screen.
pub struct ProjectedSprite<'a> {
    local_body: bool,
    atlas: &'a SpriteAtlas,
    anim: usize,
    frame: usize,
    angle: usize,
    /// Cell of the anchor.
    pub cell: [i32; 2],
    /// Raw height of the anchor.
    pub height: i32,
    dissolve: u8,
    /// Screen cells per cell of the sheet.
    scale: i32,
    is_upside_down: bool,
    pub health: Option<[i32; 2]>,
    pub is_reflection: bool,
    /// Distance along the view direction, for the drawing order.
    pub dist: f32,
}

impl<'a> ProjectedSprite<'a> {
    /// Project `entry`. `None` if it can not be seen or has no reflection.
    ///
    /// For a reflection pass the mirrored camera and the water surface.
    pub fn new(
        entry: &SpriteRenderEntry,
        atlas: &'a SpriteAtlas,
        camera: &GameCamera,
        mirror: Option<f32>,
    ) -> Option<Self> {
        if mirror.is_some() && !atlas.has_reflection {
            return None;
        }
        let place = match &camera.sphere_view {
            Some(view) => view.project_sprite(entry.anchor())?,
            None => place_on_plane(entry, camera, mirror)?,
        };
        let anim = if entry.anim < atlas.anims.len() {
            entry.anim
        } else {
            0
        };
        Some(Self {
            atlas,
            anim,
            local_body: entry.local_body && mirror.is_none(),
            frame: entry.frame % atlas.anims[anim],
            angle: angle_index(entry.yaw - camera.yaw, atlas.angles),
            cell: place.sample.map(|v| (v - 1) >> 1),
            height: place.height,
            scale: place.scale,
            is_upside_down: place.is_upside_down,
            dissolve: entry.dissolve,
            health: entry.health,
            is_reflection: mirror.is_some(),
            dist: place.dist,
        })
    }

    /// Draw on `canvas`. Only samples behind the sprite and on its side of the water are
    /// covered.
    pub fn blit(&self, canvas: &mut Canvas, water: f32) {
        let [frame_w, frame_h] = self.atlas.frame_size.map(|v| v as i32);
        let [anchor_x, anchor_y, anchor_z] = self.atlas.anchors[self.is_reflection as usize];
        let frame = self
            .atlas
            .frame(self.anim, self.frame, self.angle, self.is_reflection);
        let scale = self.scale;
        let left = self.cell[0] - anchor_x / 2 * scale;
        let bottom = self.cell[1] - anchor_y / 2 * scale;
        let [columns, rows] = canvas.size();

        for y in bottom.max(0)..(bottom + frame_h * scale).min(rows) {
            let mut row = (y - bottom) / scale;
            if self.is_upside_down {
                row = frame_h - 1 - row;
            }
            for x in left.max(0)..(left + frame_w * scale).min(columns) {
                let mut src = frame[(row * frame_w + (x - left) / scale) as usize];
                if self.is_upside_down {
                    src.gl = flipped_glyph(src.gl);
                }
                let height = (2 * src.spare as i32 + anchor_z) as f32 * 0.5 * SPRITE_CELL_HEIGHT
                    + self.height as f32;
                let is_above = height >= water;
                let is_below = height <= water;
                if !(if self.is_reflection {
                    is_below
                } else {
                    is_above
                }) {
                    continue;
                }
                let quadrants = canvas.quadrants([x, y]);
                let cell = canvas.index([x, y]);
                let src = dissolved(&src, self.dissolve);
                if blit_cell(
                    &mut canvas.cells[cell],
                    &src,
                    &mut canvas.samples.samples,
                    quadrants,
                    height,
                ) {
                    canvas.drawn.push(cell);
                } else if self.local_body
                    && !is_invisible(&src)
                    && src.fg != SPRITE_SWOOSH_INDEX
                    && src.bk != SPRITE_SWOOSH_INDEX
                {
                    // A hidden XP cell shades the foreground, without opening
                    // the geometry or changing a single depth sample.
                    let dst = &mut canvas.cells[cell];
                    let shade = silhouette(dst.bk);
                    dst.fg = shade;
                    dst.bk = shade;
                    dst.gl = FULL_BLOCK;
                    canvas.drawn.push(cell);
                }
            }
        }
    }
}

fn silhouette(color: u8) -> u8 {
    if !(16..232).contains(&color) {
        return 17;
    }
    let c = color - 16;
    let shade = 16 + (c / 36 / 2) * 36 + (c / 6 % 6 / 2) * 6 + c % 6 / 2;
    if shade == color { 60 } else { shade }
}

#[test]
fn silhouette_tints_foliage_and_contrasts_black() {
    assert_eq!(silhouette(46), 28);
    assert_ne!(silhouette(16), 16);
}

/// Where a sprite is on the screen.
pub(super) struct SpritePlace {
    pub sample: [i32; 2],
    /// Raw height, or what takes its place in the samples.
    pub height: i32,
    /// For the drawing order.
    pub dist: f32,
    /// Screen cells per cell of the sheet.
    pub scale: i32,
    pub is_upside_down: bool,
}

/// `None` if it can not be seen. `mirror` is the water surface for reflections.
fn place_on_plane(
    entry: &SpriteRenderEntry,
    camera: &GameCamera,
    mirror: Option<f32>,
) -> Option<SpritePlace> {
    let [x, y, z] = entry.anchor();
    let hc = HEIGHT_CELLS as f32;
    let point = [x * hc, y * hc, z].map(f64::from);
    let dist = camera.view_distance(point);
    let in_range = (1.0 / MAX_SCALE..=MAX_SCALE).contains(&dist);
    if camera.perspective && !entry.is_character && !in_range {
        return None;
    }
    let above = (z + 0.5).floor() as i32 + LIFT;
    Some(SpritePlace {
        sample: camera.project_to_sample(point)?,
        height: mirror.map_or(above, |water| (2.0 * water) as i32 - above),
        dist,
        scale: 1,
        is_upside_down: false,
    })
}

/// A cell of a body that fades into the beam.
fn dissolved(cell: &AnsiCell, dissolve: u8) -> AnsiCell {
    let fade = |color| match color {
        SPRITE_TRANSPARENT_INDEX | SPRITE_SWOOSH_INDEX => color,
        _ => timeline::dissolve_color(color, dissolve as f32 / 255.0),
    };
    AnsiCell {
        fg: fade(cell.fg),
        bk: fade(cell.bk),
        ..*cell
    }
}

/// Sheet row for a facing relative to the camera, in degrees.
pub(crate) fn angle_index(mut degrees: f32, angles: usize) -> usize {
    while degrees <= -180.0 {
        degrees += 360.0;
    }
    while degrees > 180.0 {
        degrees -= 360.0;
    }
    let index = (degrees * angles as f32 / 360.0 + 0.5).floor() as i32;
    index.rem_euclid(angles as i32) as usize
}

/// The glyph whose foreground covers the quadrants in `mask`, if there is one.
fn half_block(mask: u8) -> Option<u8> {
    match mask {
        SPRITE_MASK_LOWER => Some(LOWER_HALF),
        SPRITE_MASK_UPPER => Some(UPPER_HALF),
        SPRITE_MASK_LEFT => Some(LEFT_HALF),
        SPRITE_MASK_RIGHT => Some(RIGHT_HALF),
        _ => None,
    }
}

/// A shade as dense as the quadrants in `mask`.
fn shade(mask: u8) -> u8 {
    match mask {
        1 | 2 | 4 | 8 => 176,
        6 | 9 => 177,
        _ => 178,
    }
}

/// Whether nothing of a sprite cell can be seen.
pub fn is_invisible(cell: &AnsiCell) -> bool {
    const CLEAR: u8 = SPRITE_TRANSPARENT_INDEX;
    let is_blank = cell.gl == b' ' || cell.gl == 0;
    (cell.bk == CLEAR && (cell.fg == CLEAR || is_blank))
        || (cell.gl == FULL_BLOCK && cell.fg == CLEAR)
}

/// Draw one sprite cell. Returns whether anything was visible.
pub(super) fn blit_cell(
    dst: &mut AnsiCell,
    src: &AnsiCell,
    samples: &mut [Sample],
    quadrants: [usize; 4],
    height: f32,
) -> bool {
    const CLEAR: u8 = SPRITE_TRANSPARENT_INDEX;
    if is_invisible(src) {
        return false;
    }
    let is_blank = src.gl == b' ' || src.gl == 0;

    // Swooshes in the foreground do not hide what comes later.
    let is_fg_swoosh = src.fg == SPRITE_SWOOSH_INDEX;
    let has_swoosh = is_fg_swoosh || src.bk == SPRITE_SWOOSH_INDEX;
    let is_half_block = !has_swoosh
        && (src.fg == CLEAR || src.bk == CLEAR)
        && (LOWER_HALF..=UPPER_HALF).contains(&src.gl);
    let drawn_quadrants = match (is_half_block, src.gl, src.bk == CLEAR) {
        (false, ..) => SPRITE_MASK_FULL,
        (_, LOWER_HALF, true) | (_, UPPER_HALF, false) => SPRITE_MASK_LOWER,
        (_, LEFT_HALF, true) | (_, RIGHT_HALF, false) => SPRITE_MASK_LEFT,
        (_, RIGHT_HALF, true) | (_, LEFT_HALF, false) => SPRITE_MASK_RIGHT,
        _ => SPRITE_MASK_UPPER,
    };
    let mut mask = 0;
    for (i, &quadrant) in quadrants.iter().enumerate() {
        let sample = &mut samples[quadrant];
        if drawn_quadrants & (1 << i) != 0 && height >= sample.height {
            mask |= 1 << i;
            if !is_fg_swoosh {
                sample.height = height;
            }
        }
    }
    if mask == 0 {
        return false;
    }
    let is_full = mask == SPRITE_MASK_FULL;
    let rest = SPRITE_MASK_FULL ^ mask;

    if is_fg_swoosh {
        if src.gl == FULL_BLOCK && is_full {
            dst.bk = lighten_color(dst.bk);
            dst.fg = lighten_color(dst.fg);
            return true;
        }
        let fg = lighten_color(average_glyph(dst, mask));
        dst.bk = if src.bk == CLEAR {
            average_glyph(dst, rest)
        } else {
            src.bk
        };
        dst.fg = fg;
        dst.gl = src.gl;
    } else if src.bk == SPRITE_SWOOSH_INDEX {
        if is_blank && is_full {
            dst.bk = lighten_color(dst.bk);
            dst.fg = lighten_color(dst.fg);
            return true;
        }
        let bk = lighten_color(average_glyph(dst, rest));
        dst.fg = if src.fg == CLEAR {
            average_glyph(dst, mask)
        } else {
            src.fg
        };
        dst.bk = bk;
        dst.gl = src.gl;
    } else if is_half_block {
        let color = if src.bk == CLEAR { src.fg } else { src.bk };
        dst.bk = average_glyph(dst, rest);
        (dst.gl, dst.fg) = match half_block(mask) {
            Some(glyph) => (glyph, color),
            None => (shade(mask), src.fg),
        };
    } else if src.bk != CLEAR && src.fg == CLEAR && is_blank {
        if is_full {
            dst.gl = FULL_BLOCK;
        } else {
            dst.bk = average_glyph(dst, rest);
            dst.gl = half_block(mask).unwrap_or(shade(mask));
        }
        dst.fg = src.bk;
    } else if src.bk == CLEAR && src.gl == FULL_BLOCK {
        if is_full {
            *dst = AnsiCell {
                gl: b' ',
                fg: src.bk,
                bk: src.fg,
                ..*dst
            };
        } else {
            dst.bk = average_glyph(dst, rest);
            dst.fg = src.fg;
            dst.gl = half_block(mask).unwrap_or(shade(mask));
        }
    } else if is_full {
        if src.bk != CLEAR && src.fg != CLEAR {
            *dst = *src;
        } else {
            dst.bk = average_glyph(dst, SPRITE_MASK_FULL);
            dst.fg = src.fg;
            dst.gl = src.gl;
        }
    } else {
        dst.bk = average_glyph(dst, rest);
        (dst.gl, dst.fg) = match half_block(mask) {
            Some(glyph) => (glyph, average_glyph(src, mask)),
            // As in C++, from the cell whose background has just changed.
            None => (shade(mask), average_glyph(dst, mask)),
        };
    }
    true
}

/// The frame a world sprite shows at `time_us`. `reps` are the ticks it holds the
/// first frame, plays forwards (per frame), holds the last and plays backwards (per
/// frame). Port of C++ `AnimateSpriteInst`.
pub fn animate(length: usize, frame: i32, reps: [i32; 4], time_us: u64) -> usize {
    let len = length as i32;
    let total = reps[0] + reps[1] * len + reps[2] + reps[3] * len;
    if total <= 0 {
        return (frame % len).max(0) as usize;
    }
    let time = ((time_us >> 14) % total as u64) as i32;
    let forward_end = reps[0] + reps[1] * len;
    let reverse_start = forward_end + reps[2];
    let frame = if time < reps[0] {
        0
    } else if reps[1] > 0 && time < forward_end {
        (time - reps[0]) / reps[1]
    } else if time >= reverse_start && reps[3] > 0 {
        len - 1 - (time - reverse_start) / reps[3]
    } else {
        len - 1
    };
    frame.clamp(0, len - 1) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: u8 = SPRITE_TRANSPARENT_INDEX;

    fn cell(gl: u8, fg: u8, bk: u8) -> AnsiCell {
        AnsiCell {
            fg,
            bk,
            gl,
            spare: 0,
        }
    }

    /// Draw `src` at height 10 over a '#' where the quadrants in `hidden` are nearer.
    fn draw(src: AnsiCell, hidden: u8) -> (bool, AnsiCell, [f32; 4]) {
        let mut samples = vec![Sample::clear_state(); 4];
        for (i, sample) in samples.iter_mut().enumerate() {
            sample.height = if hidden & (1 << i) != 0 { 20.0 } else { 0.0 };
        }
        let mut dst = cell(b' ', 40, 50);
        let drawn = blit_cell(&mut dst, &src, &mut samples, [0, 1, 2, 3], 10.0);
        (drawn, dst, std::array::from_fn(|i| samples[i].height))
    }

    #[test]
    fn opaque_cells_replace_what_they_cover() {
        let src = cell(b'x', 20, 30);
        assert_eq!(draw(src, 0), (true, src, [10.0; 4]));
        let (drawn, dst, heights) = draw(src, SPRITE_MASK_UPPER);
        assert!(drawn);
        assert_eq!((dst.gl, dst.bk), (LOWER_HALF, 50));
        assert_eq!(heights, [10.0, 10.0, 20.0, 20.0]);
        assert!(!draw(src, SPRITE_MASK_FULL).0);
    }

    #[test]
    fn transparent_cells_draw_nothing() {
        for src in [
            cell(b'x', CLEAR, CLEAR),
            cell(b' ', 20, CLEAR),
            cell(FULL_BLOCK, CLEAR, 30),
        ] {
            let (drawn, dst, heights) = draw(src, 0);
            assert!(!drawn);
            assert_eq!((dst, heights), (cell(b' ', 40, 50), [0.0; 4]));
        }
    }

    #[test]
    fn half_blocks_leave_their_transparent_half() {
        let (_, dst, heights) = draw(cell(UPPER_HALF, 20, CLEAR), 0);
        assert_eq!(dst, cell(UPPER_HALF, 20, 50));
        assert_eq!(heights, [0.0, 0.0, 10.0, 10.0]);
        // The same half given as the background of the lower one.
        assert_eq!(draw(cell(LOWER_HALF, CLEAR, 20), 0).1, dst);
    }

    #[test]
    fn swooshes_brighten_without_hiding() {
        let (_, dst, heights) = draw(cell(FULL_BLOCK, SPRITE_SWOOSH_INDEX, CLEAR), 0);
        assert_eq!(dst, cell(b' ', lighten_color(40), lighten_color(50)));
        assert_eq!(heights, [0.0; 4]);
    }

    #[test]
    fn angles_wrap_around() {
        let indices = [0.0, 22.0, 23.0, 180.0, -180.0, -90.0, 350.0, 720.0];
        assert_eq!(indices.map(|a| angle_index(a, 8)), [0, 0, 1, 4, 4, 6, 0, 0]);
        assert_eq!(angle_index(123.0, 1), 0);
    }

    #[test]
    fn world_sprites_play_forwards_and_backwards() {
        let at = |tick: u64| animate(3, 0, [2, 1, 1, 1], tick << 14);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7, 8].map(at),
            [0, 0, 0, 1, 2, 2, 2, 1, 0]
        );
        assert_eq!(animate(3, 4, [0; 4], 123_456_789), 1);
    }
}
