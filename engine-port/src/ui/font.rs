//! The large menu font: proportional letters of up to 5x5 cells in three skins,
//! ported from C++ `font1.cpp`. It has A-Z, 0-9, space, `.`, `?` and five [`icon`]s;
//! all other characters, small letters too, are skipped.

use bevy::prelude::*;

use super::cells::{Blit, Clip, Rect, UiCells};
use super::sprites;
use crate::render::sprite_atlas::SpriteAtlas;

/// Characters with a picture instead of a letter.
pub mod icon {
    pub const OFF: char = '\x01';
    pub const ON: char = '\x02';
    pub const SUBMENU: char = '\x03';
    pub const BACK: char = '\x04';
}

const COLUMNS: usize = 13;
const ROWS: usize = 4;
const CELL: i32 = 5;
const LINE_HEIGHT: i32 = 4;

/// Distance to the next letter, by position in the sheet.
const ADVANCE: [i32; 44] = [
    3, 3, 3, 3, 3, 3, 3, 3, 2, 3, 3, 3, 4, 3, 3, 3, 3, 3, 3, 3, 3, 3, 4, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 4, 2, 3, 4, 3, 3, 4, 4, 3,
];

/// Palette colors of the sheet, dark to light, and what the other skins have instead.
const GREY: [u8; 3] = [102, 145, 231];
const GOLD: [u8; 3] = [228, 220, 220];
const PINK: [u8; 3] = [219, 201, 207];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FontSkin {
    #[default]
    Grey,
    Gold,
    Pink,
}

/// How [`Font1::paint`] draws. A [`FontSkin`] alone will do.
#[derive(Debug, Clone, Copy, Default)]
pub struct FontStyle {
    pub skin: FontSkin,
    pub underline: bool,
    /// As in [`Blit`].
    pub dither: i32,
}

impl From<FontSkin> for FontStyle {
    fn from(skin: FontSkin) -> Self {
        Self { skin, ..default() }
    }
}

#[derive(Resource)]
pub struct Font1 {
    /// Grey, gold, pink.
    skins: [SpriteAtlas; 3],
}

impl Default for Font1 {
    fn default() -> Self {
        let grey = sprites::load(include_bytes!("../../assets/sprites/font-1.xp"));
        let recolored = |colors: [u8; 3]| {
            let mut sheet = grey.clone();
            for cell in sheet.frames.iter_mut().flatten() {
                for color in [&mut cell.fg, &mut cell.bk] {
                    if let Some(i) = GREY.iter().position(|grey| grey == color) {
                        *color = colors[i];
                    }
                }
            }
            sheet
        };
        let (gold, pink) = (recolored(GOLD), recolored(PINK));
        Self {
            skins: [grey, gold, pink],
        }
    }
}

impl Font1 {
    /// Width and height of a text in cells.
    pub fn size(text: impl AsRef<[u8]>) -> [i32; 2] {
        let lines = text.as_ref().split(|&c| c == b'\n');
        let widths = lines.map(|line| line.iter().filter_map(|&c| glyph(c)).map(advance).sum());
        widths.fold([0, 0], |[width, height], line: i32| {
            [width.max(line), height + LINE_HEIGHT]
        })
    }

    /// Draw a text. The position is the lower left corner of its first line; further
    /// lines go below.
    pub fn paint(
        &self,
        cells: &mut UiCells,
        x: i32,
        y: i32,
        text: impl AsRef<[u8]>,
        style: impl Into<FontStyle>,
    ) {
        let style = style.into();
        let (mut pen_x, mut pen_y) = (x, y);
        for &character in text.as_ref() {
            if character == b'\n' {
                (pen_x, pen_y) = (x, pen_y - LINE_HEIGHT);
            } else if let Some(glyph) = glyph(character) {
                let column = (glyph % COLUMNS) as i32 * CELL;
                let row = (ROWS - 1 - glyph / COLUMNS) as i32 * CELL;
                self.blit(cells, pen_x, pen_y, [column, row], [CELL, CELL], style);
                if style.underline {
                    self.underline(cells, pen_x, pen_y, advance(glyph), style);
                }
                pen_x += advance(glyph);
            }
        }
    }

    /// Draw a line below a text that starts at the same position and has this width.
    pub fn underline(
        &self,
        cells: &mut UiCells,
        x: i32,
        y: i32,
        width: i32,
        style: impl Into<FontStyle>,
    ) {
        let style = style.into();
        let end = x + width + 1;
        for x in (x..end).step_by(CELL as usize) {
            let from = [(COLUMNS as i32 - 1) * CELL, 0];
            self.blit(cells, x, y - 1, from, [CELL.min(end - x), 1], style);
        }
    }

    /// Draw the part of the sheet that starts at `from`.
    fn blit(
        &self,
        cells: &mut UiCells,
        x: i32,
        y: i32,
        from: [i32; 2],
        size: [i32; 2],
        style: FontStyle,
    ) {
        let clip = Clip::Source(Rect {
            x0: from[0],
            y0: from[1],
            x1: from[0] + size[0],
            y1: from[1] + size[1],
        });
        let how = Blit {
            clip,
            dither: style.dither,
            ..default()
        };
        cells.blit(&self.skins[style.skin as usize], 0, x, y, how);
    }
}

/// Position of a character in the sheet.
fn glyph(character: u8) -> Option<usize> {
    let position = match character {
        b'A'..=b'Z' => character - b'A',
        b'0'..=b'9' => character - b'0' + 26,
        b' ' => 36,
        b'.' => 37,
        b'?' => 38,
        1..=5 => character - 1 + 39,
        _ => return None,
    };
    Some(position as usize)
}

fn advance(glyph: usize) -> i32 {
    ADVANCE[glyph]
}
