//! Pixels of glyphs, frames and whole sheets.

use std::io::Cursor;
use std::sync::LazyLock;

use asciicker_editor::canvas::Rect;
use asciicker_editor::fonts::Font;
use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb, Sheet};
use asciicker_viewer::{Error, Result};

/// Width and height of a glyph.
pub const GLYPH: usize = 12;
/// Layers before this one tell the engine about the sheet; the game does not draw them.
pub const FIRST_DRAWN: usize = 2;

const SPACE: u32 = 32;

pub static FONT: LazyLock<Font> = LazyLock::new(|| {
    let file = include_bytes!("../../../assets/fonts/cp437_12x12.png");
    let image = image::load_from_memory(file).expect("the font is part of the program");
    Font {
        name: "cp437_12x12".into(),
        glyph: [GLYPH; 2],
        pixels: image.into_luma8().into_raw(),
    }
});

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picture {
    pub size: [usize; 2],
    /// By rows.
    pub pixels: Vec<Rgb>,
}

impl Picture {
    pub fn new(size: [usize; 2], color: Rgb) -> Self {
        Self {
            size,
            pixels: vec![color; size[0] * size[1]],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Rgb> {
        (x < self.size[0] && y < self.size[1]).then(|| self.pixels[y * self.size[0] + x])
    }

    /// Nothing happens outside of the picture.
    pub fn set(&mut self, x: usize, y: usize, color: Rgb) {
        if x < self.size[0] && y < self.size[1] {
            self.pixels[y * self.size[0] + x] = color;
        }
    }

    /// Draw a cell with its upper left corner at a pixel.
    pub fn draw(&mut self, [x, y]: [usize; 2], cell: Cell) {
        for dy in 0..GLYPH {
            for dx in 0..GLYPH {
                if let Some(color) = color(cell, [dx, dy]) {
                    self.set(x + dx, y + dy, color);
                }
            }
        }
    }

    /// A dashed frame around an area that may reach out of the picture. `dash` is how many
    /// pixels have the color and how many have not.
    pub fn frame(&mut self, area: Rect, color: Rgb, dash: [i32; 2]) {
        let Rect { x, y, w, h } = area;
        let is_drawn = |i: &i32| i % (dash[0] + dash[1]) < dash[0];
        let mut set = |x: i32, y: i32| {
            if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) {
                self.set(x, y, color);
            }
        };
        for line in 0..2 {
            for i in (0..w).filter(is_drawn) {
                set(x + i, y + line);
                set(x + i, y + h - 1 - line);
            }
            for i in (0..h).filter(is_drawn) {
                set(x + line, y + i);
                set(x + w - 1 - line, y + i);
            }
        }
    }

    /// Smaller, but in the same proportions, if it is larger than `size` in a direction.
    pub fn thumbnail(&self, size: usize) -> Self {
        let largest = self.size[0].max(self.size[1]).max(size);
        let small = self.size.map(|v| (v * size / largest).max(1));
        self.part([0; 2], self.size, small)
    }

    /// Put another picture in the middle.
    pub fn center(&mut self, other: &Self) {
        for y in 0..other.size[1] {
            for x in 0..other.size[0] {
                let place =
                    |v: usize, i: usize| (v + self.size[i] / 2).checked_sub(other.size[i] / 2);
                if let (Some(to_x), Some(to_y)) = (place(x, 0), place(y, 1)) {
                    self.set(to_x, to_y, other.pixels[y * other.size[0] + x]);
                }
            }
        }
    }

    /// The part of the picture, black where there is none, in another size.
    pub fn part(&self, from: [usize; 2], part: [usize; 2], size: [usize; 2]) -> Self {
        scaled(|x, y| self.get(x, y), from, part, size)
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        let [w, h] = self.size.map(|size| size as u32);
        let pixels = self.pixels.iter().flat_map(|&[r, g, b]| [r, g, b, 255]);
        let image = image::RgbaImage::from_raw(w, h, pixels.collect());
        let image = image.ok_or_else(|| Error("the picture is too large".into()))?;
        let mut file = Cursor::new(Vec::new());
        image
            .write_to(&mut file, image::ImageFormat::Png)
            .map_err(|error| Error(error.to_string()))?;
        Ok(file.into_inner())
    }
}

fn scaled(
    get: impl Fn(usize, usize) -> Option<Rgb>,
    from: [usize; 2],
    part: [usize; 2],
    size: [usize; 2],
) -> Picture {
    let source = |i: usize, axis: usize| from[axis] + (2 * i + 1) * part[axis] / (2 * size[axis]);
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        let y = source(y, 1);
        pixels.extend((0..size[0]).map(|x| get(source(x, 0), y).unwrap_or_default()));
    }
    Picture { size, pixels }
}

/// The color of a pixel of a cell, None where it is transparent.
fn color(cell: Cell, at: [usize; 2]) -> Option<Rgb> {
    if cell.glyph != 0 && cell.glyph != SPACE && covers(cell.glyph, at) {
        Some(cell.fg)
    } else {
        (cell.bg != MAGENTA).then_some(cell.bg)
    }
}

/// A glyph that the font does not have is a crossed box.
fn covers(glyph: u32, [x, y]: [usize; 2]) -> bool {
    match u8::try_from(glyph) {
        Ok(glyph) => FONT.pixel(glyph, [x, y]),
        Err(_) => {
            let edge = [0, GLYPH - 1];
            edge.contains(&x) || edge.contains(&y) || x == y || x + y == GLYPH - 1
        }
    }
}

/// The visible layers of a sheet over each other. The largest sheets have 19 million pixels, so
/// only those that are looked at are drawn.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub sheet: &'a Sheet,
    pub visible: &'a [bool],
    /// The heights are shown too, over a chessboard that starts at this cell.
    board: Option<[usize; 2]>,
}

impl<'a> View<'a> {
    /// As the game shows them.
    pub fn new(sheet: &'a Sheet, visible: &'a [bool]) -> Self {
        Self {
            sheet,
            visible,
            board: None,
        }
    }

    /// For editing the frame that starts at a cell.
    pub fn of_frame(sheet: &'a Sheet, visible: &'a [bool], corner: [usize; 2]) -> Self {
        Self {
            sheet,
            visible,
            board: Some(corner),
        }
    }

    pub fn size(&self) -> [usize; 2] {
        let layer = &self.sheet.layers[1];
        [layer.width * GLYPH, layer.height * GLYPH]
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Rgb> {
        let [w, h] = self.size();
        if x >= w || y >= h {
            return None;
        }
        let cell = [x / GLYPH, y / GLYPH];
        let at = [x % GLYPH, y % GLYPH];
        let first = if self.board.is_some() {
            FIRST_DRAWN - 1
        } else {
            FIRST_DRAWN
        };
        let layers = self.sheet.layers.iter().zip(self.visible).skip(first).rev();
        let mut shown = layers.filter(|(_, visible)| **visible);
        let color = shown.find_map(|(layer, _)| color(layer.get(cell[0], cell[1])?, at));
        Some(color.unwrap_or(match self.board {
            None => [0; 3],
            Some(corner) if (cell[0] - corner[0] + cell[1] - corner[1]).is_multiple_of(2) => {
                [80; 3]
            }
            Some(_) => [64; 3],
        }))
    }

    /// See [`Picture::part`].
    pub fn part(&self, from: [usize; 2], part: [usize; 2], size: [usize; 2]) -> Picture {
        scaled(|x, y| self.get(x, y), from, part, size)
    }
}

/// The first cells of the layer that tells most about a sheet.
pub fn draw_thumbnail(sheet: &Sheet, cells: usize) -> Picture {
    let layer = &sheet.layers[FIRST_DRAWN.min(sheet.layers.len() - 1)];
    let [w, h] = [layer.width, layer.height].map(|size| size.min(cells));
    let mut picture = Picture::new([w * GLYPH, h * GLYPH], [0; 3]);
    for y in 0..h {
        for x in 0..w {
            picture.draw([x * GLYPH, y * GLYPH], layer.cell(x, y));
        }
    }
    picture
}
