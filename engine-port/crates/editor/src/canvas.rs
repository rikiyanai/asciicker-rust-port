//! A grid of glyphs that the window shows over the map.

use crate::materials::Rgb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// Of code page 437, or the id of an extended one.
    pub glyph: u32,
    pub fg: Rgb,
    /// Without one the map stays visible behind the glyph.
    pub bg: Option<Rgb>,
}

/// In cells, from the upper left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, [x, y]: [i32; 2]) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    pub fn common(&self, other: &Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Self {
            x,
            y,
            w: ((self.x + self.w).min(other.x + other.w) - x).max(0),
            h: ((self.y + self.h).min(other.y + other.h) - y).max(0),
        }
    }

    /// The rectangle without a border of one cell.
    pub fn inner(&self) -> Self {
        Self::new(self.x + 1, self.y + 1, self.w - 2, self.h - 2)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Canvas {
    size: [i32; 2],
    cells: Vec<Option<Cell>>,
    /// Nothing is drawn outside of it.
    pub clip: Rect,
}

impl Canvas {
    pub fn new(size: [i32; 2]) -> Self {
        let size = size.map(|v| v.max(0));
        Self {
            size,
            cells: vec![None; (size[0] * size[1]) as usize],
            clip: Rect::new(0, 0, size[0], size[1]),
        }
    }

    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    /// By rows, from the top.
    pub fn cells(&self) -> &[Option<Cell>] {
        &self.cells
    }

    pub fn put(&mut self, x: i32, y: i32, cell: Cell) {
        if self.clip.contains([x, y]) {
            let slot = &mut self.cells[(x + y * self.size[0]) as usize];
            let below = slot.and_then(|old| old.bg);
            *slot = Some(Cell {
                bg: cell.bg.or(below),
                ..cell
            });
        }
    }

    pub fn text(&mut self, x: i32, y: i32, text: &str, fg: Rgb, bg: Option<Rgb>) {
        for (x, letter) in (x..).zip(text.chars()) {
            let glyph = u8::try_from(letter).ok().filter(u8::is_ascii);
            let glyph = glyph.unwrap_or(b'?').into();
            self.put(x, y, Cell { glyph, fg, bg });
        }
    }

    pub fn fill(&mut self, rect: Rect, cell: Cell) {
        let rect = rect.common(&self.clip);
        for y in rect.y..rect.y + rect.h {
            for x in rect.x..rect.x + rect.w {
                self.put(x, y, cell);
            }
        }
    }

    pub fn frame(&mut self, rect: Rect, fg: Rgb, bg: Rgb) {
        let (right, bottom) = (rect.x + rect.w - 1, rect.y + rect.h - 1);
        let mut put = |x, y, glyph| {
            let bg = Some(bg);
            self.put(x, y, Cell { glyph, fg, bg });
        };
        for x in rect.x + 1..right {
            put(x, rect.y, 196);
            put(x, bottom, 196);
        }
        for y in rect.y + 1..bottom {
            put(rect.x, y, 179);
            put(right, y, 179);
        }
        put(rect.x, rect.y, 218);
        put(right, rect.y, 191);
        put(rect.x, bottom, 192);
        put(right, bottom, 217);
    }

    pub fn recolor_frame(&mut self, rect: Rect, fg: Rgb) {
        for y in rect.y..rect.y + rect.h {
            for x in rect.x..rect.x + rect.w {
                let inside = rect.inner().contains([x, y]);
                if !inside && self.clip.contains([x, y]) {
                    let cell = &mut self.cells[(x + y * self.size[0]) as usize];
                    *cell = cell.map(|cell| Cell { fg, ..cell });
                }
            }
        }
    }

    /// A line over the map between two cells.
    pub fn line(&mut self, from: [f32; 2], to: [f32; 2], glyph: u32, fg: Rgb) {
        let way = [to[0] - from[0], to[1] - from[1]];
        // Longer ones leave the screen anyway.
        let steps = way[0].abs().max(way[1].abs()).ceil().min(4096.0) as i32;
        for i in 0..=steps {
            let part = i as f32 / steps.max(1) as f32;
            let [x, y] = [0, 1].map(|axis| (from[axis] + way[axis] * part).floor() as i32);
            let bg = None;
            self.put(x, y, Cell { glyph, fg, bg });
        }
    }
}
