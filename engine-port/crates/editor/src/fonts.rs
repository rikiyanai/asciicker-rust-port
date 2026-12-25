//! The fonts that the window can draw its cells with.

use crate::assets::Library;

/// Glyphs in a row and in a column of the image of a font.
pub const SIDE: usize = 16;
/// The font of a new session.
const FIRST_FONT: &str = "cp437_10x10";

#[derive(Debug, Clone)]
pub struct Font {
    pub name: String,
    /// Width and height of a glyph in pixels.
    pub glyph: [usize; 2],
    /// How much the glyphs cover each pixel of the image, by rows.
    pub pixels: Vec<u8>,
}

impl Font {
    /// Where a pixel of a glyph is in the image.
    fn place(&self, glyph: u8, [x, y]: [usize; 2]) -> usize {
        let [w, h] = self.glyph;
        let glyph = usize::from(glyph);
        (glyph / SIDE * h + y) * SIDE * w + glyph % SIDE * w + x
    }

    pub fn pixel(&self, glyph: u8, at: [usize; 2]) -> bool {
        self.pixels[self.place(glyph, at)] > 127
    }

    pub fn toggle(&mut self, glyph: u8, at: [usize; 2]) {
        let place = self.place(glyph, at);
        self.pixels[place] = if self.pixels[place] > 127 { 0 } else { 255 };
    }

    /// How much of its quarters each glyph covers from 0 to 4: upper right, upper left, lower
    /// right and lower left.
    pub fn coverage(&self) -> Vec<[u32; 4]> {
        let [w, h] = self.glyph.map(|size| size / 2);
        let quarter = |glyph: u8, right: usize, low: usize| {
            let rows = (0..h).flat_map(|y| (0..w).map(move |x| [right * w + x, low * h + y]));
            let sum: u32 = rows
                .map(|at| u32::from(self.pixels[self.place(glyph, at)]))
                .sum();
            let quarter = (255 * w * h / 4) as u32;
            (sum + quarter / 2) / quarter.max(1)
        };
        let glyphs = 0..=255;
        glyphs
            .map(|glyph| {
                [(1, 0), (0, 0), (1, 1), (0, 1)].map(|(right, low)| quarter(glyph, right, low))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Fonts {
    pub list: Vec<Font>,
    pub active: usize,
    /// Goes up when a pixel changes.
    pub revision: u64,
}

impl Fonts {
    pub fn load(library: &Library) -> Self {
        let names = library.files(&["fonts"], ".png").into_iter();
        let fonts = names.filter_map(|name| {
            let path = library.root()?.join("fonts").join(&name);
            let image = image::open(path).ok()?.to_luma8();
            let glyph = [image.width(), image.height()].map(|size| size as usize / SIDE);
            Some(Font {
                name: name.trim_end_matches(".png").into(),
                glyph,
                pixels: image.into_raw(),
            })
        });
        let mut list: Vec<Font> = fonts.collect();
        list.sort_by_key(|font| font.glyph[0] * font.glyph[1]);
        let mut fonts = Self {
            list,
            ..Self::default()
        };
        fonts.reset();
        fonts
    }

    /// Use the font of a new session.
    pub fn reset(&mut self) {
        let first = self.list.iter().position(|font| font.name == FIRST_FONT);
        self.active = first.unwrap_or(0);
    }

    pub fn font(&self) -> Option<&Font> {
        self.list.get(self.active)
    }

    /// The tables of the renderer for the active font: what `coverage` tells of all glyphs, and
    /// the darker color for each of xterm.
    pub fn tables(&self) -> String {
        let mut text = String::new();
        let coverage = self.font().map(Font::coverage).unwrap_or_default();
        for row in coverage.chunks(SIDE) {
            for [a, b, c, d] in row {
                text += &format!("0x{a}{b}{c}{d},");
            }
            text.push('\n');
        }
        text += "--------\ndarken\n";
        for color in 0..=255u8 {
            let cube = color.checked_sub(16).filter(|&color| color < 216);
            text += &match cube {
                Some(color) => {
                    let [r, g, b] = [color / 36, color / 6 % 6, color % 6];
                    let [r, g, b] = [r, g, b].map(|v| v.saturating_sub(1));
                    format!("0x{:02X},", 16 + 36 * r + 6 * g + b)
                }
                None => "0xFF,".into(),
            };
            if color % 16 == 15 {
                text.push('\n');
            }
        }
        text
    }
}
