//! Writes a sprite sheet and checks the file that came out.

use std::io::Write;
use std::path::Path;

use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb, Sheet};
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::{Error, Result, at, fail};

const WHITE: Rgb = [255; 3];

/// The order of the frames: the angles from top to bottom; in each row all animations, then
/// their reflections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub angles: usize,
    /// Frames of each animation.
    pub animations: Vec<usize>,
}

impl Layout {
    /// Frames in one row, with the reflections.
    pub fn columns(&self) -> usize {
        2 * self.animations.iter().sum::<usize>()
    }

    /// Why no sheet can have this layout.
    pub fn check(&self) -> Result<()> {
        if self.animations.is_empty() || self.animations.contains(&0) {
            fail!(
                "Animation frame counts must be >= 1, got: {:?}.",
                self.animations
            );
        }
        digit(self.angles)?;
        self.animations.iter().try_for_each(|&n| digit(n).map(drop))
    }
}

/// The glyph for a number in the first row of layer 0: 0-9, A-Z.
fn digit(value: usize) -> Result<u32> {
    (u32::try_from(value).ok())
        .and_then(|value| char::from_digit(value, 36))
        .map(|digit| digit.to_ascii_uppercase() as u32)
        .ok_or_else(|| Error(format!("value out of encodable range [0,35]: {value}")))
}

/// One frame converted to cells, row by row.
pub type Frame = Vec<Cell>;

/// The drawn cells of all frames, row by row.
#[derive(Debug)]
pub struct Cells {
    pub width: usize,
    pub cells: Vec<Cell>,
}

/// Puts frames of `width` cells into the places of the layout.
pub fn arrange(frames: &[Frame], width: usize, layout: &Layout) -> Result<Cells> {
    layout.check()?;
    let columns = layout.columns();
    if frames.len() != layout.angles * columns {
        fail!(
            "Frame count mismatch: expected {} (angles={}, anims={:?}, projs=2), got {} frames",
            layout.angles * columns,
            layout.angles,
            layout.animations,
            frames.len()
        );
    }
    let sheet_width = columns * width;
    if 1 + layout.animations.len() > sheet_width {
        fail!(
            "Metadata header needs {} cells (1 angles + {} anims) but sheet is only {sheet_width} \
             cells wide. Reduce animation count or increase frame width.",
            1 + layout.animations.len(),
            layout.animations.len()
        );
    }
    let mut cells = Vec::new();
    for row in frames.chunks(columns) {
        for y in 0..row[0].len() / width {
            for frame in row {
                cells.extend_from_slice(&frame[y * width..][..width]);
            }
        }
    }
    Ok(Cells {
        width: sheet_width,
        cells,
    })
}

/// Writes the file: layer 0 names the layout, 1 holds the height, 2 the picture, 3 is free.
pub fn save(path: &Path, layout: &Layout, drawn: &Cells) -> Result<()> {
    let filled = |glyph: char, fg, bg| {
        let glyph = glyph as u32;
        vec![Cell { glyph, fg, bg }; drawn.cells.len()]
    };
    let mut names = filled(' ', [0; 3], [0; 3]);
    let numbers = std::iter::once(&layout.angles).chain(&layout.animations);
    for (cell, &number) in names.iter_mut().zip(numbers) {
        cell.glyph = digit(number)?;
        cell.fg = WHITE;
    }
    let layers = [
        &names,
        &filled('9', [200; 3], [0; 3]),
        &drawn.cells,
        &filled('\0', [0; 3], MAGENTA),
    ];

    let height = drawn.cells.len() / drawn.width;
    let mut bytes = Vec::new();
    bytes.extend((-1_i32).to_le_bytes());
    bytes.extend((layers.len() as u32).to_le_bytes());
    for layer in layers {
        bytes.extend((drawn.width as i32).to_le_bytes());
        bytes.extend((height as i32).to_le_bytes());
        for x in 0..drawn.width {
            for cell in layer[x..].iter().step_by(drawn.width) {
                bytes.extend(cell.glyph.to_le_bytes());
                bytes.extend(cell.fg);
                bytes.extend(cell.bg);
            }
        }
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(at(folder))?;
    }
    let file = std::fs::File::create(path).map_err(at(path))?;
    let mut file = GzEncoder::new(file, Compression::best());
    (file.write_all(&bytes))
        .and_then(|()| file.finish())
        .and_then(|file| file.sync_all())
        .map_err(at(path))
}

/// Reads a written file again; says what the game could not use.
pub fn validate(path: &Path) -> Result<()> {
    let sheet = Sheet::read(path).map_err(|error| Error(error.to_string()))?;
    let mut errors = Vec::new();
    if sheet.layers.len() < 3 {
        errors.push(format!("{} layers, at least 3 needed", sheet.layers.len()));
    }
    for (index, layer) in sheet.layers.iter().enumerate() {
        if layer.width == 0 || layer.height == 0 {
            let (width, height) = (layer.width, layer.height);
            errors.push(format!(
                "invalid dimensions at layer {index}: {width}x{height}"
            ));
        }
        if layer.cells().iter().any(|cell| cell.glyph > 255) {
            errors.push(format!("invalid glyph at layer {index}"));
        }
    }
    // The size is known to be positive only without errors.
    if errors.is_empty()
        && sheet
            .atlas()
            .is_none_or(|atlas| atlas.animations.is_empty())
    {
        errors.push("No animation frame counts found".into());
    }
    if !errors.is_empty() {
        fail!(
            "XP file {} is not valid: {}",
            path.display(),
            errors.join("; ")
        );
    }
    Ok(())
}
