//! Draws the keyboard on the screen. What its keys do is in [`crate::input`].

use bevy::prelude::*;

use super::cells::{Blit, Clip, Rect, UiCells};
use super::sprites;
use crate::asset_loader::constants::SPRITE_TRANSPARENT_INDEX;
use crate::input::OnScreenKeyboard;
use crate::render::sprite_atlas::SpriteAtlas;

const COLUMNS: usize = 10;
const ROWS: usize = 3;
/// Cells of one sign on the sheets of the caps.
const CAP: i32 = 5;

/// Sizes of the keys and distances between them, for one width of the grid.
#[derive(Debug, Clone, Copy)]
struct Layout {
    /// Which of the five sheets.
    sheet: usize,
    width: i32,
    height: i32,
    row_height: i32,
    /// Cells a pressed key goes down.
    travel: i32,
    /// Height of the sign over the middle of the key.
    cap_lift: i32,
}

impl Layout {
    fn new(columns: i32) -> Self {
        let sheet = ((2 * (columns - 1) / 21 + 1 - 7) / 2).clamp(0, 4) as usize;
        Self {
            sheet,
            width: 7 + 2 * sheet as i32,
            height: [8, 8, 10, 13, 15][sheet],
            row_height: [5, 5, 6, 8, 9][sheet],
            travel: (sheet > 0) as i32,
            cap_lift: (sheet > 2) as i32,
        }
    }

    fn total_height(&self) -> i32 {
        2 * self.row_height + self.height
    }

    /// Lower left corner of a key; row 0 is the top one.
    fn key(&self, columns: i32, row: usize, column: usize) -> [i32; 2] {
        let total_width = 21 * (self.width - 1) / 2 + 1;
        let shift = if row == 1 { self.width / 2 } else { 0 };
        [
            (columns - total_width) / 2 + column as i32 * (self.width - 1) + shift,
            (ROWS - 1 - row) as i32 * self.row_height,
        ]
    }
}

/// What the keyboard looks like at the moment.
#[derive(Debug, Clone, Default)]
pub struct KeyboardLook {
    /// Letters, digits or signs.
    pub plane: usize,
    /// Rows that are below the edge of the grid.
    pub hidden: i32,
    pub lit: [[bool; COLUMNS]; ROWS],
    /// The third in which a gamepad types, and row and column of the key it points at.
    pub pad: Option<(usize, Option<(usize, usize)>)>,
}

impl KeyboardLook {
    pub fn new(keyboard: &OnScreenKeyboard, has_pad: bool, hidden: i32) -> Self {
        let lit =
            std::array::from_fn(|row| std::array::from_fn(|column| keyboard.lit(row, column)));
        Self {
            plane: keyboard.plane,
            hidden,
            lit,
            pad: has_pad.then(|| (keyboard.pad_section(), keyboard.pad_cap())),
        }
    }
}

#[derive(Resource)]
pub struct KeyboardPainter {
    /// Keys of 7 to 15 columns. Side by side: normal, in the third of the gamepad, lit.
    keys: [SpriteAtlas; 5],
    /// Signs of the three planes.
    caps: [SpriteAtlas; 3],
}

impl Default for KeyboardPainter {
    fn default() -> Self {
        Self {
            keys: [
                sprites::load(include_bytes!("../../assets/sprites/keyb-07.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-09.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-11.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-13.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-15.xp")),
            ],
            caps: [
                sprites::load(include_bytes!("../../assets/sprites/keyb-caps-a.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-caps-b.xp")),
                sprites::load(include_bytes!("../../assets/sprites/keyb-caps-c.xp")),
            ],
        }
    }
}

impl KeyboardPainter {
    /// Rows it covers on a grid of so many columns.
    pub fn height(columns: i32) -> i32 {
        Layout::new(columns).total_height()
    }

    pub fn paint(&self, cells: &mut UiCells, look: &KeyboardLook) {
        let layout = Layout::new(cells.width());
        let source = |x0, y0, width, height| Blit {
            clip: Clip::Source(Rect {
                x0,
                y0,
                x1: x0 + width,
                y1: y0 + height,
            }),
            ..default()
        };
        for row in 0..ROWS {
            for column in (0..COLUMNS).rev() {
                let [x, mut y] = layout.key(cells.width(), row, column);
                y -= look.hidden;
                let mut part = 0;
                let mut lit = look.lit[row][column];
                if let Some((section, target)) = look.pad {
                    let keys = if row == 1 { 3 } else { 4 };
                    part = (3 * section..3 * section + keys).contains(&column) as i32;
                    lit |= target == Some((row, column));
                }
                if lit {
                    part = 2;
                    y -= layout.travel;
                }
                let key = source(part * layout.width, 0, layout.width, layout.height);
                cells.blit(&self.keys[layout.sheet], 0, x, y, key);
                let from = [column as i32, (ROWS - 1 - row) as i32].map(|n| n * CAP);
                cells.blit(
                    &self.caps[look.plane],
                    0,
                    x + layout.width / 2 - 2,
                    y + layout.height / 2 - 2 + layout.cap_lift,
                    source(from[0], from[1], CAP, CAP),
                );
            }
        }
    }

    /// Row and column of every key and the cells that belong to it, as x, y, width and
    /// height. Where keys overlap the first one counts.
    pub fn areas(&self, columns: i32) -> Vec<((usize, usize), [i32; 4])> {
        let layout = Layout::new(columns);
        let sheet = &self.keys[layout.sheet];
        let is_solid = |x: i32, y: i32| {
            let cell = sheet.frames[0][(y * sheet.frame_size[0] as i32 + x) as usize];
            cell.bk != SPRITE_TRANSPARENT_INDEX && cell.gl != b' ' && cell.gl != 0
                || cell.fg != SPRITE_TRANSPARENT_INDEX && cell.gl != 219
        };
        let mut areas = Vec::new();
        for row in (0..ROWS).rev() {
            for column in 0..COLUMNS {
                let [left, bottom] = layout.key(columns, row, column);
                for y in 0..layout.height {
                    let mut x = 0;
                    while x < layout.width {
                        let start = x;
                        while x < layout.width && is_solid(x, y) {
                            x += 1;
                        }
                        if x > start {
                            areas.push(((row, column), [left + start, bottom + y, x - start, 1]));
                        }
                        x += 1;
                    }
                }
            }
        }
        areas
    }

    /// Row and column of the key at a cell.
    pub fn key_at(&self, columns: i32, [x, y]: [i32; 2]) -> Option<(usize, usize)> {
        let areas = self.areas(columns);
        let hit = areas.iter().find(|(_, [left, bottom, width, _])| {
            y == *bottom && (*left..left + width).contains(&x)
        });
        hit.map(|&(key, _)| key)
    }
}
