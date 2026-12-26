//! Sprite atlases: XP layers merged and cut into frames, ported from C++
//! `LoadSpriteLayer` (`sprite.cpp`).
//!
//! Layer 0 holds the layout as digits along its edge: the number of view angles,
//! the length of each animation and the anchor of the frames. Frames of one angle
//! share a row. If there are angles, the right half holds the water reflections.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::asset_loader::constants::{
    HEIGHT_SCALE, SPRITE_CYAN, SPRITE_GLYPH_FULL_BLOCK, SPRITE_GLYPH_HALF_LEFT,
    SPRITE_GLYPH_HALF_LOWER, SPRITE_GLYPH_HALF_RIGHT, SPRITE_GLYPH_HALF_UPPER,
    SPRITE_HEIGHT_UNDEFINED, SPRITE_LIGHTEN_AMOUNT, SPRITE_MAGENTA, SPRITE_MASK_FULL,
    SPRITE_MASK_LEFT, SPRITE_MASK_LOWER, SPRITE_MASK_RIGHT, SPRITE_MASK_UPPER, SPRITE_SWOOSH_INDEX,
    SPRITE_TRANSPARENT_INDEX,
};
use crate::asset_loader::error::AssetError;
use crate::asset_loader::xp_sprite::{PackedSprite, XpCell, XpSprite};
use crate::render::glyph_coverage::{average_glyph_transparent, lighten_color};
use crate::render::quantize::rgb2pal;
use crate::render::sprite_blit::is_invisible;
use crate::render::types::AnsiCell;
use crate::world::instance::Bbox;

pub const CYAN: [u8; 3] = [SPRITE_CYAN.0, SPRITE_CYAN.1, SPRITE_CYAN.2];
pub const MAGENTA: [u8; 3] = [SPRITE_MAGENTA.0, SPRITE_MAGENTA.1, SPRITE_MAGENTA.2];
const MAX_ANIMS: usize = 16;

/// How a sheet is divided into frames.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetLayout {
    /// Whether there are frames for the water reflection.
    pub has_reflection: bool,
    /// Number of view angles.
    pub angles: usize,
    /// Length of each animation in frames. Never empty.
    pub anims: Vec<usize>,
    /// Frame width and height in cells.
    pub frame_size: [usize; 2],
    /// Anchor of the frames and of their reflections: x and y in half cells from the
    /// lower left corner, and a height offset in half cells.
    pub anchors: [[i32; 3]; 2],
}

/// A sprite ready to be drawn.
#[derive(Debug, Clone)]
pub struct SpriteAtlas {
    pub layout: SheetLayout,
    /// Frames in atlas order. Cells start at the lower left; `spare` is their height
    /// above the ground in cells.
    pub frames: Vec<Vec<AnsiCell>>,
}

impl std::ops::Deref for SpriteAtlas {
    type Target = SheetLayout;

    fn deref(&self) -> &SheetLayout {
        &self.layout
    }
}

impl SheetLayout {
    pub fn read(xp: &XpSprite) -> Result<Self, AssetError> {
        let (width, height) = (xp.width as usize, xp.height as usize);
        let layout = &xp.layers[0].cells;
        let digit = |x: usize, y: usize| {
            (x < width && y < height)
                .then(|| layout_digit(layout[x * height + y].glyph))
                .flatten()
        };

        let angles = digit(0, 0).filter(|&n| n > 0);
        let has_reflection = angles.is_some();
        let angles = angles.unwrap_or(1) as usize;
        let mut anims: Vec<usize> = (1..=MAX_ANIMS)
            .map_while(|x| digit(x, 0).filter(|&len| len > 0))
            .map(|len| len as usize)
            .collect();
        if anims.is_empty() {
            anims.push(1);
        }

        let columns = anims.iter().sum::<usize>() * if has_reflection { 2 } else { 1 };
        if !width.is_multiple_of(columns) || !height.is_multiple_of(angles) {
            return Err(AssetError::InvalidDimensions(width, height));
        }
        let frame_size = [width / columns, height / angles];
        let [frame_w, frame_h] = frame_size.map(|v| v as i32);

        let mut anchors = [[frame_w, 0, 0], [frame_w, 2 * frame_h, 0]];
        let in_frame = |y: &i32| *y <= 2 * frame_h;
        if let Some(y) = digit(0, 1).filter(in_frame) {
            anchors[0][1] = y;
        }
        if let Some(y) = digit(1, 1).filter(in_frame) {
            anchors[1][1] = 2 * frame_h - y;
        }
        for (x, anchor) in anchors.iter_mut().enumerate() {
            if let Some(z) = digit(x, 2) {
                anchor[2] = -z;
            }
        }

        Ok(Self {
            has_reflection,
            angles,
            anims,
            frame_size,
            anchors,
        })
    }

    /// Frames of one view angle, with the reflections.
    pub fn columns(&self) -> usize {
        self.anims.iter().sum::<usize>() * if self.has_reflection { 2 } else { 1 }
    }

    /// Whether the frames in this column are reflections.
    pub fn is_reflection(&self, column: usize) -> bool {
        self.has_reflection && 2 * column >= self.columns()
    }

    /// Index of a cell of the sheet; `x` and `y` count from the upper left corner of the frame.
    pub fn index(&self, angle: usize, column: usize, x: usize, y: usize) -> usize {
        let [width, height] = self.frame_size;
        (column * width + x) * height * self.angles + angle * height + y
    }
}

impl SpriteAtlas {
    pub fn from_xp(xp: &XpSprite) -> Result<Self, AssetError> {
        Self::cut(xp, &merge_layers(xp))
    }

    /// Only the swoosh: the last layer of a drawn sheet, or the picture of a sheet that shows
    /// nothing else.
    pub fn swoosh(xp: &XpSprite, is_drawn: bool) -> Result<Self, AssetError> {
        let layer = if is_drawn { xp.layers.len() - 1 } else { 2 };
        Self::cut(xp, &xp.layers[layer].cells)
    }

    /// Cut `cells`, laid out as `xp`, into frames.
    fn cut(xp: &XpSprite, cells: &[XpCell]) -> Result<Self, AssetError> {
        for layer in &xp.layers[..3] {
            if let Some(cell) = layer.cells.iter().find(|cell| cell.glyph > 255) {
                return Err(AssetError::Parse(format!(
                    "sprite glyph {} is not CP437",
                    cell.glyph
                )));
            }
        }
        let layout = SheetLayout::read(xp)?;
        let keys = &xp.layers[0].cells;
        let heights = &xp.layers[1].cells;
        let height = |i: usize| cell_height(heights[i].glyph);
        Ok(Self::from_cells(layout, |i| {
            (&cells[i], keys[i].bg, height(i))
        }))
    }

    /// Takes each cell of the sheet with the color that is transparent there, and its height.
    pub fn from_cells<'a>(
        layout: SheetLayout,
        cell: impl Fn(usize) -> (&'a XpCell, [u8; 3], u8),
    ) -> Self {
        let mut frames = Vec::with_capacity(layout.angles * layout.columns());
        for angle in 0..layout.angles {
            for column in 0..layout.columns() {
                // Reflections are darker.
                let divisor = if layout.is_reflection(column) {
                    400
                } else {
                    255
                };
                let [width, height] = layout.frame_size;
                let mut frame = Vec::with_capacity(width * height);
                for y in (0..height).rev() {
                    for x in 0..width {
                        let (cell, key, above) = cell(layout.index(angle, column, x, y));
                        frame.push(convert_cell(cell, key, above, divisor));
                    }
                }
                frames.push(frame);
            }
        }
        Self { layout, frames }
    }

    /// The first animation of `swoosh` over `animation` of `below`, which starts again as often
    /// as needed.
    pub fn with_swoosh(below: &Self, animation: usize, swoosh: &Self) -> Self {
        let columns = below.frame_size[0];
        let mut frames = Vec::with_capacity(swoosh.frames.len());
        for angle in 0..swoosh.angles {
            for is_reflection in [false, true] {
                for i in 0..swoosh.anims[0] {
                    let below_frame = i % below.anims[animation];
                    let mut frame = below
                        .frame(animation, below_frame, angle, is_reflection)
                        .to_vec();
                    let over = swoosh.frame(0, i, angle, is_reflection);
                    for (y, row) in over.chunks(swoosh.frame_size[0]).enumerate() {
                        for (x, cell) in row.iter().enumerate() {
                            if !is_invisible(cell) {
                                frame[y * columns + x] = *cell;
                            }
                        }
                    }
                    frames.push(frame);
                }
            }
        }
        Self {
            layout: SheetLayout {
                anims: vec![swoosh.anims[0]],
                ..below.layout.clone()
            },
            frames,
        }
    }

    /// The red marker shown for actors nobody has drawn.
    pub fn marker() -> Self {
        let mut cells = [b'#'; 9];
        cells[4] = b'!';
        let frame = cells.map(|gl| AnsiCell {
            fg: 196,
            bk: 16,
            gl,
            spare: 0,
        });
        Self {
            layout: SheetLayout {
                has_reflection: true,
                angles: 1,
                anims: vec![1],
                frame_size: [3, 3],
                anchors: [[3, 0, 0], [3, 6, 0]],
            },
            frames: vec![frame.to_vec(); 2],
        }
    }

    /// `anim` if the sprite has it, else the first one.
    pub fn anim_or_first(&self, anim: i32) -> usize {
        let anim = usize::try_from(anim).ok();
        anim.filter(|&anim| anim < self.anims.len()).unwrap_or(0)
    }

    /// The cells of one frame. `anim`, `frame` and `angle` must be in range.
    pub fn frame(&self, anim: usize, frame: usize, angle: usize, reflection: bool) -> &[AnsiCell] {
        let columns = self.frames.len() / self.angles;
        let first = if reflection { columns / 2 } else { 0 };
        let start: usize = self.anims[..anim].iter().sum();
        &self.frames[angle * columns + first + start + frame]
    }

    /// Bounds of the sprite standing at `pos`, for culling. Heights are raw.
    pub fn bounds(&self, pos: [f32; 3]) -> Bbox {
        const ZOOM: f32 = 2.0 / 3.0;
        let cell_height = HEIGHT_SCALE as f32 / 30f32.to_radians().cos();
        let half_width = self.frame_size[0] as f32 * 0.5 * ZOOM;
        let below = self.anchors[0][1] as f32 * 0.5 * cell_height;
        let above = self.frame_size[1] as f32 * cell_height - below;
        [
            pos[0] - half_width,
            pos[0] + half_width,
            pos[1] - half_width,
            pos[1] + half_width,
            pos[2] - below * ZOOM,
            pos[2] + above * ZOOM,
        ]
        .map(f64::from)
    }
}

/// `0`-`9` and `A`-`Z` in either case.
fn layout_digit(glyph: u32) -> Option<i32> {
    char::from_u32(glyph)?
        .to_digit(36)
        .map(|digit| digit as i32)
}

/// Height above the ground from layer 1, or [`SPRITE_HEIGHT_UNDEFINED`].
pub fn cell_height(glyph: u32) -> u8 {
    match glyph as u8 {
        digit @ b'0'..=b'9' => digit - b'0',
        letter @ b'A'..=b'Z' => letter - b'A' + 10,
        _ => SPRITE_HEIGHT_UNDEFINED,
    }
}

fn convert_cell(cell: &XpCell, key: [u8; 3], height: u8, divisor: u32) -> AnsiCell {
    let is_hidden = cell.bg == MAGENTA;
    let convert = |rgb: [u8; 3]| {
        if rgb == CYAN {
            SPRITE_SWOOSH_INDEX
        } else if is_hidden || rgb == key {
            SPRITE_TRANSPARENT_INDEX
        } else {
            let [r, g, b] = rgb.map(|v| (v as u32 * 5 + 128) / divisor);
            (16 + 36 * r + 6 * g + b) as u8
        }
    };
    AnsiCell {
        fg: convert(cell.fg),
        bk: convert(cell.bg),
        gl: u8::try_from(cell.glyph).unwrap_or(b'?'),
        spare: height,
    }
}

/// Layer 2 with the layers above it merged in. Cyan cells of the last layer are
/// swooshes, which brighten what is below them.
pub fn merge_layers(xp: &XpSprite) -> Vec<XpCell> {
    let mut merged = xp.layers[2].cells.clone();
    let last = xp.layers.len() - 1;
    for (i, layer) in xp.layers.iter().enumerate().skip(3) {
        for ((base, over), layout) in merged.iter_mut().zip(&layer.cells).zip(&xp.layers[0].cells) {
            if i == last && over.fg == CYAN {
                merge_swoosh(base, *over, layout.bg);
            } else if over.bg != MAGENTA {
                *base = *over;
            }
        }
    }
    merged
}

pub fn merge_swoosh(base: &mut XpCell, mut swoosh: XpCell, key: [u8; 3]) {
    let is_hidden = base.bg == MAGENTA;
    let fg_transparent = is_hidden || base.fg == key;
    let bg_transparent = is_hidden || base.bg == key;
    if swoosh.bg == CYAN {
        swoosh.glyph = SPRITE_GLYPH_FULL_BLOCK;
    }

    let mask = match swoosh.glyph {
        0 | 32 => {
            if swoosh.bg != MAGENTA {
                *base = swoosh;
            }
            return;
        }
        SPRITE_GLYPH_HALF_LOWER => SPRITE_MASK_LOWER,
        SPRITE_GLYPH_HALF_LEFT => SPRITE_MASK_LEFT,
        SPRITE_GLYPH_HALF_RIGHT => SPRITE_MASK_RIGHT,
        SPRITE_GLYPH_HALF_UPPER => SPRITE_MASK_UPPER,
        _ => {
            if fg_transparent && bg_transparent {
                *base = swoosh;
                return;
            }
            let brighten = |rgb: [u8; 3], transparent: bool| {
                if transparent {
                    CYAN
                } else {
                    rgb.map(|v| v.saturating_add(SPRITE_LIGHTEN_AMOUNT))
                }
            };
            base.fg = brighten(base.fg, fg_transparent);
            base.bg = brighten(base.bg, bg_transparent);
            return;
        }
    };

    let palette = |rgb: [u8; 3], transparent: bool| {
        if transparent {
            SPRITE_TRANSPARENT_INDEX
        } else {
            rgb2pal(rgb)
        }
    };
    let cell = AnsiCell {
        fg: palette(base.fg, fg_transparent),
        bk: palette(base.bg, bg_transparent),
        gl: u8::try_from(base.glyph).unwrap_or(b'?'),
        spare: 0,
    };
    let below = average_glyph_transparent(&cell, mask);
    let beside = average_glyph_transparent(&cell, SPRITE_MASK_FULL ^ mask);
    base.glyph = swoosh.glyph;
    base.bg = if swoosh.bg != key {
        swoosh.bg
    } else if below == SPRITE_TRANSPARENT_INDEX || beside == SPRITE_TRANSPARENT_INDEX {
        // C++ takes a transparent color beside the swoosh for a real one.
        key
    } else {
        palette_rgb(beside)
    };
    base.fg = if below == SPRITE_TRANSPARENT_INDEX {
        CYAN
    } else {
        palette_rgb(lighten_color(below))
    };
}

/// RGB of a color cube index.
fn palette_rgb(index: u8) -> [u8; 3] {
    let c = index as i32 - 16;
    [c / 36, c % 36 / 6, c % 36 % 6].map(|v| (v * 51) as u8)
}

/// Sprites by name.
#[derive(Resource, Default)]
pub struct SpriteRegistry {
    /// Handles of sprites that are still loading.
    pub pending: HashMap<String, Handle<PackedSprite>>,
    pub loaded: HashMap<String, SpriteAtlas>,
}

impl SpriteRegistry {
    /// Start loading `sprites/<name>.xp` unless that has already happened.
    pub fn request(&mut self, name: &str, asset_server: &AssetServer) {
        if !self.loaded.contains_key(name) && !self.pending.contains_key(name) {
            let path = format!("sprites/{}.xp", name.trim_end_matches(".xp"));
            self.pending
                .insert(name.to_string(), asset_server.load(path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::xp_sprite::XpLayer;

    const KEY: [u8; 3] = [0, 0, 0];
    const WHITE: [u8; 3] = [255; 3];

    fn cell(glyph: char, fg: [u8; 3], bg: [u8; 3]) -> XpCell {
        XpCell {
            glyph: glyph as u32,
            fg,
            bg,
        }
    }

    /// Layers given as rows of cells.
    fn sprite(layers: &[Vec<Vec<XpCell>>]) -> XpSprite {
        let (height, width) = (layers[0].len(), layers[0][0].len());
        XpSprite {
            version: -1,
            width: width as u32,
            height: height as u32,
            layers: layers
                .iter()
                .map(|rows| XpLayer {
                    width: width as u32,
                    height: height as u32,
                    cells: (0..width)
                        .flat_map(|x| rows.iter().map(move |row| row[x]))
                        .collect(),
                })
                .collect(),
        }
    }

    fn text(rows: &[&str], fg: [u8; 3], bg: [u8; 3]) -> Vec<Vec<XpCell>> {
        rows.iter()
            .map(|row| row.chars().map(|c| cell(c, fg, bg)).collect())
            .collect()
    }

    #[test]
    fn layout_digits_cut_the_sheet_into_frames() {
        // Two angles, animations of one and two frames, frames of 1x2 cells.
        let layout = text(&["212   ", "12    ", "34    ", "      "], WHITE, KEY);
        let heights = text(&["A     ", "0     ", "      ", "      "], WHITE, KEY);
        let picture = text(&["abcdef", "ghijkl", "mnopqr", "stuvwx"], WHITE, [51; 3]);
        let atlas = SpriteAtlas::from_xp(&sprite(&[layout, heights, picture])).unwrap();

        assert!(atlas.has_reflection);
        assert_eq!((atlas.angles, atlas.anims.as_slice()), (2, &[1, 2][..]));
        assert_eq!(atlas.frame_size, [1, 2]);
        assert_eq!(atlas.anchors, [[1, 1, -3], [1, 4 - 2, -4]]);

        let glyphs = |anim, frame, angle, reflection| -> String {
            let cells = atlas.frame(anim, frame, angle, reflection);
            cells.iter().map(|c| c.gl as char).collect()
        };
        assert_eq!(glyphs(0, 0, 0, false), "ga", "lowest row first");
        assert_eq!(glyphs(1, 1, 1, false), "uo");
        assert_eq!(glyphs(1, 0, 1, true), "wq");
        let cells = atlas.frame(0, 0, 0, false);
        assert_eq!([cells[0].spare, cells[1].spare], [0, 10]);
        let white = atlas.frame(0, 0, 0, false)[0].fg;
        let reflected = atlas.frame(0, 0, 0, true)[0].fg;
        assert_eq!(
            (white, reflected),
            (231, 16 + 3 * 43),
            "reflections are darker"
        );
    }

    #[test]
    fn a_sheet_without_digits_is_a_single_frame() {
        let blank = text(&["  ", "  "], WHITE, KEY);
        let atlas = SpriteAtlas::from_xp(&sprite(&[
            blank.clone(),
            blank,
            text(&["ab", "cd"], WHITE, KEY),
        ]))
        .unwrap();
        assert!(!atlas.has_reflection);
        assert_eq!((atlas.angles, atlas.anims.as_slice()), (1, &[1][..]));
        assert_eq!(atlas.frames.len(), 1);
        assert_eq!(atlas.frames[0][0].bk, SPRITE_TRANSPARENT_INDEX);
        assert_eq!(atlas.frames[0][0].spare, SPRITE_HEIGHT_UNDEFINED);
    }

    #[test]
    fn uneven_sheets_are_rejected() {
        let layout = text(&["2  ", "   ", "   "], WHITE, KEY);
        assert!(SpriteAtlas::from_xp(&sprite(&[layout.clone(), layout.clone(), layout])).is_err());
    }

    #[test]
    fn swooshes_brighten_and_other_cells_replace() {
        let blank = text(&["   "], WHITE, KEY);
        let base = text(&["   "], [51; 3], [102; 3]);
        let over = vec![vec![
            cell('\u{dc}', CYAN, KEY),
            cell('x', WHITE, [153; 3]),
            cell('y', WHITE, MAGENTA),
        ]];
        let merged = merge_layers(&sprite(&[blank.clone(), blank, base, over]));
        assert_eq!(merged[0].glyph, SPRITE_GLYPH_HALF_LOWER);
        assert_eq!(merged[0].bg, [102; 3]);
        assert_eq!(merged[0].fg, [153; 3], "one step brighter than below");
        assert_eq!(merged[1], cell('x', WHITE, [153; 3]));
        assert_eq!(merged[2], cell(' ', [51; 3], [102; 3]));
    }
}
