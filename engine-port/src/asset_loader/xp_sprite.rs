//! XP sprite file parser.
//!
//! Parses gzip-compressed REXPaint .xp files into structured sprite data.
//! Cell data is stored in column-major order per the REXPaint format.
//! `SpriteAtlas::from_xp` merges the layers and cuts them into frames.

use bevy::platform::collections::HashMap;
use std::io::Read;

use flate2::read::GzDecoder;

use super::constants::SPRITE_MIN_LAYERS;
use super::error::AssetError;

/// A single cell in an XP sprite layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct XpCell {
    /// CP437 glyph code point (0-255 in practice, stored as u32 in the format).
    pub glyph: u32,
    /// Foreground color (RGB888).
    pub fg: [u8; 3],
    /// Background color (RGB888).
    pub bg: [u8; 3],
}

/// A single layer of an XP sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XpLayer {
    /// Layer width in cells.
    pub width: u32,
    /// Layer height in cells.
    pub height: u32,
    /// Cell data in column-major order: index = col * height + row.
    pub cells: Vec<XpCell>,
}

/// A parsed XP sprite with all layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XpSprite {
    /// Format version (typically -1).
    pub version: i32,
    /// Sprite width in cells.
    pub width: u32,
    /// Sprite height in cells.
    pub height: u32,
    /// Layers in order: L0=colorkey, L1=height, L2=visual, L3+=overlay.
    pub layers: Vec<XpLayer>,
}

/// A sprite that waits for its use. All of them are loaded when the game begins, and they would
/// take 141 MB, though the same few cells return again and again.
#[derive(Debug, bevy::asset::Asset, bevy::reflect::TypePath)]
pub struct PackedSprite {
    /// Without the cells of its layers.
    outline: XpSprite,
    /// Every cell that is there, once.
    kinds: Vec<XpCell>,
    /// By layer: which kind comes next, and in the lowest 8 bits how often it is repeated.
    runs: Vec<Box<[u32]>>,
}

impl PackedSprite {
    const LONGEST: usize = 1 << 8;

    pub fn new(mut sprite: XpSprite) -> Self {
        let mut kinds = Vec::new();
        let mut known = HashMap::new();
        let runs = sprite.layers.iter_mut().map(|layer| {
            let cells = std::mem::take(&mut layer.cells);
            let mut runs = Vec::new();
            for run in cells.chunk_by(|a, b| a == b) {
                let kind = *known.entry(run[0]).or_insert_with(|| {
                    kinds.push(run[0]);
                    kinds.len() - 1
                });
                assert!(kind < 1 << 24, "a sprite of more than 16 million cells");
                for part in run.chunks(Self::LONGEST) {
                    runs.push((kind as u32) << 8 | (part.len() - 1) as u32);
                }
            }
            runs.into_boxed_slice()
        });
        Self {
            runs: runs.collect(),
            kinds,
            outline: sprite,
        }
    }

    pub fn unpack(&self) -> XpSprite {
        let mut sprite = self.outline.clone();
        for (layer, runs) in sprite.layers.iter_mut().zip(&self.runs) {
            layer
                .cells
                .reserve_exact((layer.width * layer.height) as usize);
            for run in runs {
                let cell = self.kinds[(run >> 8) as usize];
                let count = run % Self::LONGEST as u32 + 1;
                layer
                    .cells
                    .extend(std::iter::repeat_n(cell, count as usize));
            }
        }
        sprite
    }
}

/// Read a little-endian i32 from a byte slice at the given offset.
/// Returns an error if there are not enough bytes.
fn read_i32_le(data: &[u8], offset: usize) -> Result<i32, AssetError> {
    let end = offset + 4;
    if end > data.len() {
        return Err(AssetError::UnexpectedEof(offset));
    }
    let bytes: [u8; 4] = data[offset..end]
        .try_into()
        .map_err(|_| AssetError::UnexpectedEof(offset))?;
    Ok(i32::from_le_bytes(bytes))
}

/// Read a single XpCell (10 bytes) from the decompressed data at the given offset.
fn read_cell(data: &[u8], offset: usize) -> Result<XpCell, AssetError> {
    let end = offset + 10;
    if end > data.len() {
        return Err(AssetError::UnexpectedEof(offset));
    }
    let glyph = u32::from_le_bytes(
        data[offset..offset + 4]
            .try_into()
            .map_err(|_| AssetError::UnexpectedEof(offset))?,
    );
    let fg = [data[offset + 4], data[offset + 5], data[offset + 6]];
    let bg = [data[offset + 7], data[offset + 8], data[offset + 9]];
    Ok(XpCell { glyph, fg, bg })
}

/// Parse a gzip-compressed .xp sprite file from raw bytes.
///
/// The file format is:
/// - Gzip envelope
/// - 16-byte global header: version (i32), num_layers (i32), width (i32), height (i32)
/// - Per layer: 8-byte header (width, height -- skipped for layer 0 which shares global header)
///   followed by width*height cells in column-major order (10 bytes per cell)
///
/// # Errors
///
/// Returns `AssetError` if decompression fails, the header is invalid, or there
/// are too few layers or insufficient data.
pub fn parse_xp(bytes: &[u8]) -> Result<XpSprite, AssetError> {
    // Decompress gzip
    let mut decoder = GzDecoder::new(bytes);
    let mut decompressed = Vec::new();
    decoder.read_to_end(&mut decompressed)?;

    // Need at least 16 bytes for the global header
    if decompressed.len() < 16 {
        return Err(AssetError::UnexpectedEof(decompressed.len()));
    }

    // Parse global header
    let version = read_i32_le(&decompressed, 0)?;
    let num_layers = read_i32_le(&decompressed, 4)? as usize;
    let width = read_i32_le(&decompressed, 8)?;
    let height = read_i32_le(&decompressed, 12)?;

    if num_layers < SPRITE_MIN_LAYERS {
        return Err(AssetError::TooFewLayers(num_layers));
    }
    if width < 1 || height < 1 {
        return Err(AssetError::InvalidDimensions(
            width as usize,
            height as usize,
        ));
    }

    let width = width as u32;
    let height = height as u32;
    let cells_per_layer = width
        .checked_mul(height)
        .ok_or(AssetError::InvalidDimensions(
            width as usize,
            height as usize,
        ))? as usize;

    let mut layers = Vec::with_capacity(num_layers);
    let mut offset: usize = 16; // Start after global header

    for layer_idx in 0..num_layers {
        if layer_idx > 0 {
            // Skip per-layer width/height header (8 bytes)
            if offset + 8 > decompressed.len() {
                return Err(AssetError::UnexpectedEof(offset));
            }
            offset += 8;
        }

        // Read cells in column-major order
        let mut cells = Vec::with_capacity(cells_per_layer);
        for cell_idx in 0..cells_per_layer {
            let cell_offset = offset + cell_idx * 10;
            let cell = read_cell(&decompressed, cell_offset)?;
            cells.push(cell);
        }

        layers.push(XpLayer {
            width,
            height,
            cells,
        });

        offset += cells_per_layer * 10;
    }

    Ok(XpSprite {
        version,
        width,
        height,
        layers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprites_are_the_same_after_packing() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sprites");
        let (mut cells, mut runs, mut kinds) = (0, 0, 0);
        for file in std::fs::read_dir(folder).expect("sprites") {
            let path = file.expect("a file").path();
            if path.extension().is_none_or(|extension| extension != "xp") {
                continue;
            }
            let sprite = parse_xp(&std::fs::read(&path).expect("a file")).expect("a sprite");
            cells += sprite
                .layers
                .iter()
                .map(|layer| layer.cells.len())
                .sum::<usize>();
            let packed = PackedSprite::new(sprite.clone());
            runs += packed.runs.iter().map(|runs| runs.len()).sum::<usize>();
            kinds += packed.kinds.len();
            assert!(packed.unpack() == sprite, "{path:?}");
        }
        let size = 12 * kinds + 4 * runs;
        println!("{cells} cells of {kinds} kinds in {runs} runs");
        assert!(size < 12 * cells / 5, "{size} instead of {}", 12 * cells);
    }

    #[test]
    fn test_checked_mul_overflow_dimensions() {
        // Build a minimal valid gzip-compressed XP header with 65536x65536 dims.
        // That overflows u32 (65536 * 65536 = 2^32, wraps to 0).
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Write;

        let mut header = Vec::new();
        header.extend_from_slice(&(-1i32).to_le_bytes()); // version = -1
        header.extend_from_slice(&3i32.to_le_bytes()); // num_layers = 3
        header.extend_from_slice(&65536i32.to_le_bytes()); // width = 65536
        header.extend_from_slice(&65536i32.to_le_bytes()); // height = 65536

        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&header).unwrap();
        let compressed = encoder.finish().unwrap();

        let result = parse_xp(&compressed);
        assert!(result.is_err(), "65536x65536 should fail with overflow");
        let err = result.unwrap_err();
        match err {
            AssetError::InvalidDimensions(_, _) => {} // Expected
            other => panic!("Expected InvalidDimensions, got: {other}"),
        }
    }

    #[test]
    fn test_read_cell() {
        let mut data = vec![0u8; 10];
        // glyph = 44 (LE)
        data[0..4].copy_from_slice(&44u32.to_le_bytes());
        // fg = (85, 255, 85)
        data[4] = 85;
        data[5] = 255;
        data[6] = 85;
        // bg = (0, 170, 0)
        data[7] = 0;
        data[8] = 170;
        data[9] = 0;

        let cell = read_cell(&data, 0).unwrap();
        assert_eq!(cell.glyph, 44);
        assert_eq!(cell.fg, [85, 255, 85]);
        assert_eq!(cell.bg, [0, 170, 0]);
    }
}
