//! Materials: ramps of colored glyphs by elevation and shade, their editing and the palettes
//! of the editor.

use asciicker_sim::a3d::{MatCell, MaterialCells};

use crate::glyphs;

pub const ELEVATIONS: usize = 4;
pub const SHADES: usize = 16;
/// Below this a color counts as gray.
const GRAY_SATURATION: f32 = 0.15;

pub type Rgb = [u8; 3];
pub type PaletteColors = [Rgb; 256];
type Row = [MatCell; SHADES];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Material {
    pub cells: MaterialCells,
    /// Glyphs outside of code page 437; 0 for none. Such a cell has the glyph closest to it.
    pub extended: [[u32; SHADES]; ELEVATIONS],
}

impl Material {
    pub fn glyph(&self, elevation: usize, shade: usize) -> u32 {
        match self.extended[elevation][shade] {
            0 => self.cells[elevation][shade].gl.into(),
            glyph => glyph,
        }
    }

    pub fn set_glyph(&mut self, elevation: usize, shade: usize, glyph: u32) {
        self.cells[elevation][shade].gl = glyphs::fallback(glyph);
        self.extended[elevation][shade] = if glyph > 0xFF { glyph } else { 0 };
    }

    pub fn extended_count(&self) -> usize {
        let glyphs = self.extended.as_flattened();
        glyphs.iter().filter(|&&glyph| glyph != 0).count()
    }

    /// Spread glyphs over the shades of all elevations.
    pub fn set_glyphs(&mut self, glyphs: &[u32]) {
        for elevation in 0..ELEVATIONS {
            for shade in 0..SHADES {
                self.set_glyph(elevation, shade, glyphs[shade * glyphs.len() / SHADES]);
            }
        }
    }

    /// Move all cells of a row by one shade, around the end.
    pub fn rotate(&mut self, elevation: usize, brighter: bool) {
        if brighter {
            self.cells[elevation].rotate_right(1);
            self.extended[elevation].rotate_right(1);
        } else {
            self.cells[elevation].rotate_left(1);
            self.extended[elevation].rotate_left(1);
        }
    }

    /// Fill what is between two corners with steps from the left to the right side.
    pub fn ramp(&mut self, from: [usize; 2], to: [usize; 2], parts: Parts) {
        let [low, high] = [from[0].min(to[0]), from[0].max(to[0])];
        let [left, right] = [from[1].min(to[1]), from[1].max(to[1])];
        for elevation in low..=high {
            let ends = [left, right].map(|shade| self.cells[elevation][shade]);
            let glyphs = [left, right].map(|shade| self.glyph(elevation, shade));
            for shade in left + 1..right {
                let w = (shade - left) as f32 / (right - left) as f32;
                let mix = |a: Rgb, b: Rgb| -> Rgb {
                    std::array::from_fn(|i| {
                        (f32::from(a[i]) * (1.0 - w) + f32::from(b[i]) * w).round() as u8
                    })
                };
                let cell = &mut self.cells[elevation][shade];
                if parts.foreground {
                    cell.fg = mix(ends[0].fg, ends[1].fg);
                }
                if parts.background {
                    cell.bg = mix(ends[0].bg, ends[1].bg);
                }
                if parts.glyph {
                    let nearer = usize::from(shade - left >= right - shade);
                    self.set_glyph(elevation, shade, glyphs[nearer]);
                }
            }
        }
    }

    /// Brightness of the brightest cell of a row in percent.
    pub fn peak(&self, elevation: usize, foreground: bool) -> f32 {
        let colors = self.cells[elevation].iter();
        let colors = colors.map(|cell| if foreground { cell.fg } else { cell.bg });
        colors.map(luminance).fold(0.0, f32::max) * 100.0
    }

    /// Make a row a ramp from dark to `percent` in the hues of `original`.
    pub fn set_peak(&mut self, elevation: usize, original: &Row, foreground: bool, percent: f32) {
        let peak = (percent / 100.0).clamp(0.0, 1.0);
        for (shade, cell) in self.cells[elevation].iter_mut().enumerate() {
            let t = shade as f32 / (SHADES - 1) as f32;
            let brightness = peak * (0.08 + 0.84 * t);
            if foreground {
                cell.fg = with_luminance(original[shade].fg, brightness);
            } else {
                cell.bg = with_luminance(original[shade].bg, brightness);
            }
        }
    }

    /// Put the nearest colors of a theme in place of all colors.
    pub fn recolor(&mut self, theme: &Theme, palette: &PaletteColors) {
        for cell in self.cells.as_flattened_mut() {
            cell.fg = theme.nearest(cell.fg, palette);
            cell.bg = theme.nearest(cell.bg, palette);
        }
    }
}

/// What painting on a material changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parts {
    pub glyph: bool,
    pub foreground: bool,
    pub background: bool,
}

/// The color of a palette that is most like another one. The first of those that are.
pub fn nearest(palette: &PaletteColors, color: Rgb) -> Rgb {
    let wanted = color.map(i32::from);
    let brightest = |[r, g, b]: [i32; 3]| r.max(g).max(b);
    let distance = |other: &Rgb| {
        let other = other.map(i32::from);
        let light = brightest(wanted) - brightest(other);
        let [r, g, b] = [0, 1, 2].map(|i| (wanted[i] - other[i]).pow(2));
        16 * light * light + 2 * r + 4 * g + 3 * b
    };
    let nearest = palette.iter().min_by_key(|other| distance(other));
    *nearest.expect("a palette has colors")
}

pub fn luminance([r, g, b]: Rgb) -> f32 {
    (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
}

fn saturation(rgb: Rgb) -> f32 {
    let [r, g, b] = rgb.map(|v| f32::from(v) / 255.0);
    let (low, high) = (r.min(g.min(b)), r.max(g.max(b)));
    let delta = high - low;
    if delta <= 0.0001 {
        return 0.0;
    }
    let middle = 0.5 * (high + low);
    delta / (1.0 - (2.0 * middle - 1.0).abs())
}

fn scaled(rgb: Rgb, scale: f32) -> Rgb {
    rgb.map(|v| ((f32::from(v) / 255.0 * scale).min(1.0) * 255.0).round() as u8)
}

fn with_luminance(rgb: Rgb, target: f32) -> Rgb {
    let target = target.clamp(0.0, 1.0);
    let current = luminance(rgb);
    if current < 0.01 || saturation(rgb) < GRAY_SATURATION {
        return [(target * 255.0).round() as u8; 3];
    }
    scaled(rgb, target / current)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub name: String,
    pub colors: PaletteColors,
}

/// Colors that materials can be recolored with.
#[derive(Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    bg: Rgb,
    fg: Rgb,
    accents: [Rgb; 6],
}

const fn rgb(hex: u32) -> Rgb {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

const fn theme(name: &'static str, bg: u32, fg: u32, accents: [u32; 6]) -> Theme {
    let [a, b, c, d, e, f] = accents;
    Theme {
        name,
        bg: rgb(bg),
        fg: rgb(fg),
        accents: [rgb(a), rgb(b), rgb(c), rgb(d), rgb(e), rgb(f)],
    }
}

#[rustfmt::skip]
pub const THEMES: [Theme; 9] = [
    theme("Gruvbox", 0x282828, 0xebdbb2, [0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a]),
    theme("Nord", 0x2e3440, 0xeceff4, [0xbf616a, 0xa3be8c, 0xebcb8b, 0x5e81ac, 0xb48ead, 0x88c0d0]),
    theme("Dracula", 0x282a36, 0xf8f8f2, [0xff5555, 0x50fa7b, 0xf1fa8c, 0x6272a4, 0xbd93f9, 0x8be9fd]),
    theme("Monokai", 0x272822, 0xf8f8f2, [0xf92672, 0xa6e22e, 0xe6db74, 0x66d9ef, 0xae81ff, 0x66d9ef]),
    theme("Tokyo Night", 0x1a1b26, 0xa9b1d6, [0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0x9d7cd8, 0x7dcfff]),
    theme("Catppuccin", 0x1e1e2e, 0xcdd6f4, [0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xcba6f7, 0x94e2d5]),
    theme("Solarized", 0x002b36, 0x839496, [0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0x6c71c4, 0x2aa198]),
    theme("One Dark", 0x282c34, 0xabb2bf, [0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2]),
    theme("PicoCAD", 0x000000, 0xffffff, [0xff0033, 0xff9900, 0xffff33, 0x00ff33, 0x3399ff, 0xff6699]),
];

impl Theme {
    /// A row for each color of the theme, from dark to bright.
    pub fn palette(&self) -> PaletteColors {
        let [a, b, c, d, e, f] = self.accents;
        let rows = [
            self.bg, self.fg, a, b, c, d, e, f, a, b, c, d, e, f, self.fg, a,
        ];
        std::array::from_fn(|i| {
            let (row, step) = (i / 16, (i % 16) as f32 / 15.0);
            let target = if (8..12).contains(&row) {
                0.04 + step * 0.50
            } else {
                0.08 + step * 0.84
            };
            scaled(rows[row], target / luminance(rows[row]).max(0.01))
        })
    }

    fn nearest(&self, color: Rgb, palette: &PaletteColors) -> Rgb {
        let brightness = luminance(color);
        let row = if saturation(color) >= GRAY_SATURATION {
            let distance = |accent: &Rgb| -> i32 {
                let parts = color.iter().zip(accent);
                parts
                    .map(|(&a, &b)| (i32::from(a) - i32::from(b)).pow(2))
                    .sum()
            };
            let nearest = (0..6).min_by_key(|&i| distance(&self.accents[i]));
            2 + nearest.expect("there are accents")
        } else if brightness < luminance(self.fg) * 0.35 {
            0
        } else {
            1
        };
        palette[row * 16 + (brightness * 15.0).round().clamp(0.0, 15.0) as usize]
    }
}

/// The materials of a new map: water, grass, dirt, stone, sand, snow, mud, cobble and gravel.
/// The others are black, which marks them as free.
pub fn defaults() -> Vec<Material> {
    struct Ground {
        bg: Rgb,
        fg: Rgb,
        glyphs: [u8; ELEVATIONS],
        darkest: f32,
    }
    let ground = |bg, fg, glyphs: &[u8; ELEVATIONS], darkest| Ground {
        bg: rgb(bg),
        fg: rgb(fg),
        glyphs: *glyphs,
        darkest,
    };
    let grounds = [
        ground(0x228b22, 0x90ee90, b"\"'\"`", 0.6),
        ground(0x654321, 0xa07850, b".:,'", 0.6),
        ground(0x696969, 0xa9a9a9, b"#O8@", 0.6),
        ground(0xc2b280, 0xeee8aa, b" .:,", 0.6),
        ground(0xe6f0ff, 0xffffff, b"*+. ", 0.5),
        ground(0x402e1e, 0x60462e, b"~=-.", 0.7),
        ground(0x708090, 0xb0c4de, b"oO0@", 0.6),
        ground(0x969696, 0xbebebe, b".:;,", 0.6),
    ];
    let mut materials = vec![Material::default(); 256];
    for (elevation, row) in materials[0].cells.iter_mut().enumerate() {
        *row = [MatCell {
            fg: [[0xFF, 0xA0, 0x64, 0x00][elevation]; 3],
            gl: b", ! "[elevation],
            bg: [0xCF; 3],
            flags: 0,
        }; SHADES];
    }
    for (material, ground) in materials[1..].iter_mut().zip(grounds) {
        for (elevation, row) in material.cells.iter_mut().enumerate() {
            for (shade, cell) in row.iter_mut().enumerate() {
                let light = 1.0 - (shade as f32 / 16.0) * ground.darkest;
                let shaded = |rgb: Rgb| rgb.map(|v| (f32::from(v) * light) as u8);
                *cell = MatCell {
                    fg: shaded(ground.fg),
                    gl: ground.glyphs[elevation],
                    bg: shaded(ground.bg),
                    flags: 0,
                };
            }
        }
    }
    materials
}
