//! Changes of the cells of a layer.

use asciicker_editor::canvas::Rect;
use asciicker_viewer::sheet::{Cell, Layer, MAGENTA, Rgb};

/// What the eraser leaves, and what is outside of a layer.
pub const ERASED: Cell = Cell {
    glyph: 0,
    fg: [255; 3],
    bg: MAGENTA,
};

/// Lines and corners, each followed by what it is after a quarter turn clockwise.
const TURNS: [&[u32]; 3] = [&[218, 191, 217, 192], &[196, 179], &[195, 194, 180, 193]];

/// Some of the parts of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Parts {
    pub glyph: Option<u32>,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
}

impl Parts {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn matches(&self, cell: Cell) -> bool {
        self.glyph.is_none_or(|glyph| glyph == cell.glyph)
            && self.fg.is_none_or(|fg| fg == cell.fg)
            && self.bg.is_none_or(|bg| bg == cell.bg)
    }

    fn apply(&self, cell: Cell) -> Cell {
        Cell {
            glyph: self.glyph.unwrap_or(cell.glyph),
            fg: self.fg.unwrap_or(cell.fg),
            bg: self.bg.unwrap_or(cell.bg),
        }
    }
}

/// The cells from one corner to the other.
pub fn spanning(from: [i32; 2], to: [i32; 2]) -> Rect {
    let [x, y] = [0, 1].map(|i| from[i].min(to[i]));
    let [w, h] = [0, 1].map(|i| (from[i] - to[i]).abs() + 1);
    Rect::new(x, y, w, h)
}

pub fn bounds(layer: &Layer) -> Rect {
    Rect::new(0, 0, layer.width as i32, layer.height as i32)
}

pub fn get(layer: &Layer, x: i32, y: i32) -> Option<Cell> {
    layer.get(usize::try_from(x).ok()?, usize::try_from(y).ok()?)
}

pub fn set(layer: &mut Layer, x: i32, y: i32, cell: Cell) {
    if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) {
        layer.set(x, y, cell);
    }
}

/// Returns how many cells of `area` were in the layer and matched `find`.
pub fn replace(layer: &mut Layer, area: Rect, find: Parts, with: Parts) -> usize {
    let mut count = 0;
    let area = area.common(&bounds(layer));
    for y in area.y..area.y + area.h {
        for x in area.x..area.x + area.w {
            if let Some(cell) = get(layer, x, y).filter(|&cell| find.matches(cell)) {
                set(layer, x, y, with.apply(cell));
                count += 1;
            }
        }
    }
    count
}

pub fn fill(layer: &mut Layer, area: Rect, with: Parts) -> usize {
    replace(layer, area, Parts::default(), with)
}

/// In `area`, give `brush` its foreground where `old` has its foreground, and the same for the
/// background.
pub fn recolor(layer: &mut Layer, area: Rect, old: Cell, brush: Cell) {
    let part = |fg, bg| Parts {
        fg,
        bg,
        glyph: None,
    };
    replace(
        layer,
        area,
        part(Some(old.fg), None),
        part(Some(brush.fg), None),
    );
    replace(
        layer,
        area,
        part(None, Some(old.bg)),
        part(None, Some(brush.bg)),
    );
}

fn turned(glyph: u32, clockwise: bool) -> u32 {
    let ring = TURNS.into_iter().find_map(|ring| {
        let at = ring.iter().position(|&other| other == glyph)?;
        let step = if clockwise { 1 } else { ring.len() - 1 };
        Some(ring[(at + step) % ring.len()])
    });
    ring.unwrap_or(glyph)
}

/// Turn the cells of `area` by a quarter around its upper left corner. What does not fit in the
/// layer is lost. Returns where they are now.
pub fn rotate(layer: &mut Layer, area: Rect, clockwise: bool) -> Rect {
    let old = Block::copy(layer, area);
    let turned = Block {
        w: old.h,
        h: old.w,
        cells: (0..old.w * old.h)
            .map(|i| {
                let (x, y) = (i % old.h, i / old.h);
                let (x, y) = if clockwise {
                    (y, old.h - 1 - x)
                } else {
                    (old.w - 1 - y, x)
                };
                let cell = old.cell(x, y);
                let glyph = turned(cell.glyph, clockwise);
                Cell { glyph, ..cell }
            })
            .collect(),
    };
    let place = Rect::new(area.x, area.y, turned.w, turned.h).common(&bounds(layer));
    turned.paste(layer, place);
    place
}

/// Cells that were copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    w: i32,
    h: i32,
    /// By rows.
    cells: Vec<Cell>,
}

impl Block {
    pub fn copy(layer: &Layer, area: Rect) -> Self {
        let Rect { x, y, w, h } = area;
        let cell = |i| get(layer, x + i % w, y + i / w).unwrap_or(ERASED);
        Self {
            w,
            h,
            cells: (0..w * h).map(cell).collect(),
        }
    }

    pub fn size(&self) -> [i32; 2] {
        [self.w, self.h]
    }

    fn cell(&self, x: i32, y: i32) -> Cell {
        self.cells[(y * self.w + x) as usize]
    }

    /// Put the block in the upper left corner of `area`, without what does not fit in there.
    pub fn paste(&self, layer: &mut Layer, area: Rect) {
        for y in 0..self.h.min(area.h) {
            for x in 0..self.w.min(area.w) {
                set(layer, area.x + x, area.y + y, self.cell(x, y));
            }
        }
    }
}
