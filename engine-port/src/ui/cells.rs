//! The cells the interface draws on: the finished picture of the world as palette
//! cells, before it becomes RGB. Cell (0, 0) is at the bottom left, as in C++.
//!
//! Text is CP437, one byte per cell. Everything clips at the edges of the grid.

use bevy::prelude::*;

use crate::asset_loader::constants::SPRITE_TRANSPARENT_INDEX;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::glide::Layer;
use crate::render::glyph_coverage::average_glyph;
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::types::AnsiCell;

/// Palette colors of the interface (C++ `talkbox.h`).
pub mod color {
    pub const BLACK: u8 = 16;
    pub const DK_BLUE: u8 = 19;
    pub const DK_CYAN: u8 = 37;
    pub const DK_GREEN: u8 = 34;
    pub const LT_BLUE: u8 = 63;
    pub const LT_GREEN: u8 = 83;
    pub const LT_CYAN: u8 = 87;
    pub const DK_GREY: u8 = 102;
    pub const DK_RED: u8 = 124;
    pub const DK_MAGENTA: u8 = 127;
    pub const BROWN: u8 = 136;
    pub const LT_GREY: u8 = 145;
    pub const LT_RED: u8 = 203;
    pub const LT_MAGENTA: u8 = 207;
    pub const YELLOW: u8 = 227;
    pub const WHITE: u8 = 231;
}

const LOWER_HALF: u8 = 220;
const LEFT_HALF: u8 = 221;
const RIGHT_HALF: u8 = 222;
const UPPER_HALF: u8 = 223;
const FULL_BLOCK: u8 = 219;

/// Order in which a fading sprite loses its cells.
const DITHER: [[u8; 4]; 4] = [[1, 5, 3, 5], [6, 4, 7, 4], [3, 5, 2, 5], [8, 4, 6, 4]];

/// A rectangle from its lower left corner up to, but not including, its upper right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// Which part of a sprite is drawn.
#[derive(Debug, Clone, Copy, Default)]
pub enum Clip {
    #[default]
    None,
    /// Only this part of the sprite. Its lower left corner goes to the given position.
    Source(Rect),
    /// Only what falls into this part of the grid.
    Target(Rect),
}

/// How [`UiCells::blit`] draws.
#[derive(Debug, Clone, Copy, Default)]
pub struct Blit {
    pub clip: Clip,
    /// Drawn first, below the whole sprite.
    pub background: Option<AnsiCell>,
    /// Eighths of the sprite that are left out: 0 draws everything, 9 nothing.
    pub dither: i32,
}

/// The picture under construction. The render pipeline fills it with the world, the
/// systems of [`UiSet`](super::UiSet) draw on it in their order, and at the end the
/// cells they touched are copied to the [`AsciiCellGrid`].
///
/// Outside the game, when no world is drawn, it starts out black.
#[derive(Resource, Debug, Clone, Default)]
pub struct UiCells {
    width: i32,
    height: i32,
    cells: Vec<AnsiCell>,
    touched: Vec<bool>,
    /// By how many cells the output moves what is drawn now, and what each cell got.
    moved: [f32; 2],
    moves: Vec<[f32; 2]>,
    has_world: bool,
}

impl UiCells {
    pub fn from_cells(width: u32, mut cells: Vec<AnsiCell>) -> Self {
        let mut ui = Self::default();
        ui.load_world(width, &mut cells);
        ui
    }

    /// Start a frame with the world. `cells` belongs to a grid of `width` columns; it gets the
    /// cells of the last frame, so that their memory can be used again.
    pub fn load_world(&mut self, width: u32, cells: &mut Vec<AnsiCell>) {
        self.width = width as i32;
        self.height = (cells.len() / width as usize) as i32;
        self.touched.clear();
        self.touched.resize(cells.len(), false);
        self.moves.resize(cells.len(), [0.0; 2]);
        std::mem::swap(&mut self.cells, cells);
        self.has_world = true;
    }

    /// Whether this frame has a world below the interface.
    pub(super) fn has_world(&self) -> bool {
        self.has_world
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// All cells, the bottom row first.
    pub fn cells(&self) -> &[AnsiCell] {
        &self.cells
    }

    pub fn get(&self, x: i32, y: i32) -> Option<AnsiCell> {
        self.index(x, y).map(|i| self.cells[i])
    }

    /// The cell at a position, to change it. `None` outside the grid.
    pub fn cell_mut(&mut self, x: i32, y: i32) -> Option<&mut AnsiCell> {
        let i = self.index(x, y)?;
        self.touch(i);
        Some(&mut self.cells[i])
    }

    /// Set glyph and colors.
    pub fn put(&mut self, x: i32, y: i32, gl: u8, fg: u8, bk: u8) {
        if let Some(cell) = self.cell_mut(x, y) {
            *cell = AnsiCell {
                fg,
                bk,
                gl,
                spare: 0,
            };
        }
    }

    /// Draw a glyph over the average color of the quadrants in `mask` of what is
    /// there now. Masks as in [`average_glyph`]; 0xF is the whole cell.
    pub fn put_over(&mut self, x: i32, y: i32, gl: u8, fg: u8, mask: u8) {
        if let Some(cell) = self.cell_mut(x, y) {
            cell.bk = average_glyph(cell, mask);
            cell.fg = fg;
            cell.gl = gl;
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, cell: AnsiCell) {
        for y in y.max(0)..(y + h).min(self.height) {
            for x in x.max(0)..(x + w).min(self.width) {
                *self.cell_mut(x, y).unwrap() = cell;
            }
        }
    }

    /// Fill the whole grid.
    pub fn clear(&mut self, cell: AnsiCell) {
        self.cells.fill(cell);
        self.touched.fill(true);
        self.moves.fill([0.0; 2]);
    }

    fn touch(&mut self, i: usize) {
        self.touched[i] = true;
        self.moves[i] = self.moved;
    }

    /// Draws something that belongs to a place in the world, at the cell and with the rest that
    /// [`GameCamera::place`](crate::render::camera::GameCamera::place) gives.
    pub fn moved(&mut self, moved: [f32; 2], draw: impl FnOnce(&mut Self)) {
        let before = std::mem::replace(&mut self.moved, moved);
        draw(self);
        self.moved = before;
    }

    /// Tells the output which cells belong to the interface.
    pub fn mark(&self, layers: &mut [Layer]) {
        let cells = self.touched.iter().zip(&self.moves).zip(layers);
        for ((&is_touched, &moved), layer) in cells {
            if is_touched {
                *layer = match moved {
                    [0.0, 0.0] => Layer::Fixed,
                    moved => Layer::Moving(moved),
                };
            }
        }
    }

    /// One line of at most `max_width` cells, up to the first newline. As in C++
    /// `DrawMiniText`, nothing is drawn if the start is outside the grid.
    #[allow(clippy::too_many_arguments)]
    pub fn mini_text(
        &mut self,
        x: i32,
        y: i32,
        text: impl AsRef<[u8]>,
        fg: u8,
        bk: u8,
        max_width: i32,
    ) {
        if self.index(x, y).is_none() {
            return;
        }
        let line = text.as_ref().split(|&c| c == b'\n').next().unwrap_or(&[]);
        for (x, &gl) in (x..x + max_width.max(0)).zip(line) {
            if let Some(cell) = self.cell_mut(x, y) {
                (cell.gl, cell.fg, cell.bk) = (gl, fg, bk);
            }
        }
    }

    /// One line that may start and end outside the grid.
    pub fn label(&mut self, x: i32, y: i32, text: impl AsRef<[u8]>, fg: u8, bk: u8) {
        for (x, &gl) in (x..).zip(text.as_ref()) {
            self.put(x, y, gl, fg, bk);
        }
    }

    /// Draw frame `frame` of `sprite` with its lower left corner at a position. Clear
    /// parts of the sprite show what is below (C++ `BlitSprite`, `DitherSprite`).
    pub fn blit(&mut self, sprite: &SpriteAtlas, frame: usize, x: i32, y: i32, how: Blit) {
        if how.dither > 8 {
            return;
        }
        let [frame_w, frame_h] = sprite.frame_size.map(|v| v as i32);
        let source = match how.clip {
            Clip::Source(clip) => Rect {
                x0: clip.x0.max(0),
                y0: clip.y0.max(0),
                x1: clip.x1.min(frame_w),
                y1: clip.y1.min(frame_h),
            },
            _ => Rect {
                x0: 0,
                y0: 0,
                x1: frame_w,
                y1: frame_h,
            },
        };
        let mut target = Rect {
            x0: 0,
            y0: 0,
            x1: self.width,
            y1: self.height,
        };
        // Position of the sprite's own corner.
        let (mut left, mut bottom) = (x, y);
        match how.clip {
            Clip::None => {}
            Clip::Source(clip) => {
                left -= clip.x0;
                bottom -= clip.y0;
            }
            Clip::Target(clip) => {
                target = Rect {
                    x0: target.x0.max(clip.x0),
                    y0: target.y0.max(clip.y0),
                    x1: target.x1.min(clip.x1),
                    y1: target.y1.min(clip.y1),
                };
            }
        }

        for y in (bottom + source.y0).max(target.y0)..(bottom + source.y1).min(target.y1) {
            for x in (left + source.x0).max(target.x0)..(left + source.x1).min(target.x1) {
                if i32::from(DITHER[y as usize & 3][x as usize & 3]) <= how.dither {
                    continue;
                }
                let i = self.index(x, y).unwrap();
                if let Some(background) = how.background {
                    self.cells[i] = background;
                    self.touch(i);
                }
                let src = sprite.frames[frame][((y - bottom) * frame_w + x - left) as usize];
                if blit_cell(&mut self.cells[i], src) {
                    self.touch(i);
                }
            }
        }
    }

    /// Copy the touched cells to the grid.
    pub fn present(&mut self, grid: &mut AsciiCellGrid) {
        let rgba = |color: u8| {
            let [r, g, b] = XTERM_256_PALETTE[color as usize];
            [r, g, b, 255]
        };
        if (grid.width as i32, grid.height as i32) == (self.width, self.height) {
            for (i, cell) in self.cells.iter().enumerate() {
                if self.touched[i] {
                    grid.char_indices[i] = cell.gl as u16;
                    grid.fg_colors[i] = rgba(cell.fg);
                    grid.bg_colors[i] = rgba(cell.bk);
                }
            }
        }
        self.has_world = false;
    }

    /// Start a black frame of the size of the grid, unless the world is there already.
    pub(super) fn begin(&mut self, grid: &AsciiCellGrid) {
        if self.has_world {
            return;
        }
        (self.width, self.height) = (grid.width as i32, grid.height as i32);
        self.cells.resize(grid.cells_count(), AnsiCell::default());
        self.touched.resize(grid.cells_count(), true);
        self.moves.resize(grid.cells_count(), [0.0; 2]);
        self.clear(AnsiCell {
            fg: color::BLACK,
            bk: color::BLACK,
            gl: b' ',
            spare: 0,
        });
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let inside = (0..self.width).contains(&x) && (0..self.height).contains(&y);
        inside.then(|| (y * self.width + x) as usize)
    }
}

/// Draw one sprite cell. Returns whether anything was drawn.
fn blit_cell(dst: &mut AnsiCell, src: AnsiCell) -> bool {
    const CLEAR: u8 = SPRITE_TRANSPARENT_INDEX;
    let (ink, paper) = match src.gl {
        LOWER_HALF => (0x3, 0xC),
        LEFT_HALF => (0x5, 0xA),
        RIGHT_HALF => (0xA, 0x5),
        UPPER_HALF => (0xC, 0x3),
        _ => (0xF, 0xF),
    };
    match (src.fg == CLEAR, src.bk == CLEAR) {
        (true, true) => return false,
        (false, true) if src.gl == b' ' => return false,
        (true, false) if src.gl == FULL_BLOCK => return false,
        (false, true) => {
            dst.bk = average_glyph(dst, paper);
            dst.fg = src.fg;
            dst.gl = src.gl;
        }
        (true, false) => {
            dst.fg = average_glyph(dst, ink);
            dst.bk = src.bk;
            dst.gl = src.gl;
        }
        (false, false) => *dst = src,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(gl: u8, fg: u8, bk: u8) -> AnsiCell {
        AnsiCell {
            fg,
            bk,
            gl,
            spare: 0,
        }
    }

    #[test]
    fn only_touched_cells_reach_the_grid() {
        let mut ui = UiCells::from_cells(4, vec![cell(b'w', 20, 30); 8]);
        let mut grid = AsciiCellGrid::new(4, 2);
        ui.mini_text(2, 1, "abc", color::WHITE, color::BLACK, 9);
        // The same cell again: the grid may show another glyph for the world there.
        ui.put(0, 0, b'w', 20, 30);
        ui.present(&mut grid);
        let glyphs: Vec<u8> = grid.char_indices.iter().map(|&gl| gl as u8).collect();
        assert_eq!(glyphs, b"w     ab");
        assert_eq!(grid.cell_at(3, 1).1, [255; 4]);
    }

    #[test]
    fn frames_without_a_world_start_black() {
        let grid = AsciiCellGrid::new(3, 2);
        let mut ui = UiCells::from_cells(2, vec![cell(b'w', 20, 30); 2]);
        ui.begin(&grid);
        assert_eq!((ui.width(), ui.get(1, 0).unwrap().gl), (2, b'w'));
        ui.present(&mut AsciiCellGrid::new(2, 1));
        ui.begin(&grid);
        assert_eq!((ui.width(), ui.height()), (3, 2));
        assert_eq!(ui.get(2, 1), Some(cell(b' ', 16, 16)));
    }
}
