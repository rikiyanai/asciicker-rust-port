//! Sprite sheets (REXPaint .xp): glyph and two colours per cell, in layers.

use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};

use crate::{Error, Result, fail};

pub type Rgb = [u8; 3];

/// Background that REXPaint writes for an empty cell.
pub const MAGENTA: Rgb = [255, 0, 255];

const MAX_BYTES: u64 = 500 * 1024 * 1024;
const MAX_LAYERS: u32 = 64;
const MAX_CELLS: i64 = 10_000_000;
const CELL_BYTES: usize = 10;
/// What REXPaint writes at the start of a file.
const VERSION: i32 = -1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub glyph: u32,
    pub fg: Rgb,
    pub bg: Rgb,
}

impl Cell {
    pub const EMPTY: Cell = Cell {
        glyph: 0,
        fg: [0; 3],
        bg: MAGENTA,
    };
    pub const BLACK: Cell = Cell {
        glyph: 0,
        fg: [0; 3],
        bg: [0; 3],
    };

    /// Whether the cell shows something in a drawn layer.
    pub fn is_visible(self) -> bool {
        self.bg != MAGENTA && self.glyph != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    pub width: usize,
    pub height: usize,
    /// Row by row; the file stores columns.
    cells: Vec<Cell>,
}

impl Layer {
    pub fn new(width: usize, height: usize, cell: Cell) -> Self {
        Self {
            width,
            height,
            cells: vec![cell; width * height],
        }
    }

    pub fn cell(&self, x: usize, y: usize) -> Cell {
        self.cells[y * self.width + x]
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Cell> {
        (x < self.width && y < self.height).then(|| self.cell(x, y))
    }

    /// Nothing happens outside of the layer.
    pub fn set(&mut self, x: usize, y: usize, cell: Cell) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x] = cell;
        }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The hash the source contract calls `raw_layer_sha256`: the size and the cells by row.
    pub fn sha256(&self) -> String {
        let mut hash = Sha256::new();
        hash.update((self.width as i32).to_le_bytes());
        hash.update((self.height as i32).to_le_bytes());
        for cell in &self.cells {
            hash.update(cell.glyph.to_le_bytes());
            hash.update(cell.fg);
            hash.update(cell.bg);
        }
        hex(&hash.finalize())
    }
}

/// What the first row of layer 0 says about the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas {
    pub angles: usize,
    /// 2 when the sheet also holds the reflection.
    pub projections: usize,
    /// Frames of each animation; empty when the sheet names none.
    pub animations: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub version: i32,
    pub layers: Vec<Layer>,
}

impl Sheet {
    pub fn new(layers: Vec<Layer>) -> Self {
        Self {
            version: VERSION,
            layers,
        }
    }

    pub fn read(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)
            .map_err(|error| Error(format!("cannot read XP {}: {error}", path.display())))?;
        Self::parse(&bytes)
            .map_err(|error| Error(format!("cannot read XP {}: {error}", path.display())))
    }

    /// Reads a sheet, compressed with gzip or not.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut content = Vec::new();
        if bytes.starts_with(&[0x1f, 0x8b]) {
            GzDecoder::new(bytes)
                .take(MAX_BYTES + 1)
                .read_to_end(&mut content)
                .map_err(|error| Error(error.to_string()))?;
        } else {
            content.extend_from_slice(bytes);
        }
        if content.len() as u64 > MAX_BYTES {
            fail!("more than {MAX_BYTES} bytes");
        }
        let mut rest = content.as_slice();
        let version = i32::from_le_bytes(take(&mut rest)?);
        let count = u32::from_le_bytes(take(&mut rest)?);
        if count > MAX_LAYERS {
            fail!("{count} layers, at most {MAX_LAYERS} are possible");
        }
        let layers = (0..count)
            .map(|_| read_layer(&mut rest))
            .collect::<Result<_>>()?;
        Ok(Self { version, layers })
    }

    /// The compressed file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut content = Vec::new();
        content.extend(self.version.to_le_bytes());
        content.extend((self.layers.len() as u32).to_le_bytes());
        for layer in &self.layers {
            content.extend((layer.width as i32).to_le_bytes());
            content.extend((layer.height as i32).to_le_bytes());
            for x in 0..layer.width {
                for y in 0..layer.height {
                    let cell = layer.cell(x, y);
                    content.extend(cell.glyph.to_le_bytes());
                    content.extend(cell.fg);
                    content.extend(cell.bg);
                }
            }
        }
        let mut packer = GzEncoder::new(Vec::new(), flate2::Compression::default());
        packer
            .write_all(&content)
            .and_then(|()| packer.finish())
            .expect("writing to memory does not fail")
    }

    pub fn atlas(&self) -> Option<Atlas> {
        let first = self.layers.first()?;
        let angles = digit(first.cell(0, 0).glyph);
        let animations = (1..first.width)
            .map(|x| digit(first.cell(x, 0).glyph))
            .take_while(|&length| length > 0)
            .collect();
        Some(if angles > 0 {
            Atlas {
                angles,
                projections: 2,
                animations,
            }
        } else {
            Atlas {
                angles: 1,
                projections: 1,
                animations,
            }
        })
    }
}

fn take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N]> {
    let Some((head, tail)) = rest.split_first_chunk::<N>() else {
        fail!("the file ends too early");
    };
    *rest = tail;
    Ok(*head)
}

fn read_layer(rest: &mut &[u8]) -> Result<Layer> {
    let width = i32::from_le_bytes(take(rest)?);
    let height = i32::from_le_bytes(take(rest)?);
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > MAX_CELLS {
        fail!("a layer has the size {width}x{height}");
    }
    let (width, height) = (width as usize, height as usize);
    let Some((columns, tail)) = rest.split_at_checked(width * height * CELL_BYTES) else {
        fail!("the file ends inside a layer");
    };
    *rest = tail;
    let cells = (0..width * height)
        .map(|index| {
            let (x, y) = (index % width, index / width);
            let at = (x * height + y) * CELL_BYTES;
            let raw = &columns[at..at + CELL_BYTES];
            Cell {
                glyph: u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
                fg: [raw[4], raw[5], raw[6]],
                bg: [raw[7], raw[8], raw[9]],
            }
        })
        .collect();
    Ok(Layer {
        width,
        height,
        cells,
    })
}

/// The number a glyph of layer 0 stands for: 0-9, then A-Z; 0 for any other glyph.
fn digit(glyph: u32) -> usize {
    match glyph {
        48..=57 => glyph as usize - 48,
        65..=90 => glyph as usize - 55,
        97..=122 => glyph as usize - 87,
        _ => 0,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|error| Error(format!("cannot read {}: {error}", path.display())))?;
    Ok(hex(&Sha256::digest(bytes)))
}
