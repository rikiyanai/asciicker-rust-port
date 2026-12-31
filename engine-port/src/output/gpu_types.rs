use bevy::prelude::*;

use super::ascii_cell_grid::AsciiCellGrid;
use super::glyph_atlas::append_chars;
use crate::render::extended_cells::ExtendedCells;
use crate::render::glide::{Layer, Layers, Shift};

/// GPU uniform data matching the WGSL `Uniforms` struct layout.
///
/// Must be 16-byte aligned for GPU uniform buffer requirements.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AsciiUniforms {
    /// Width of a single glyph in pixels.
    pub font_width: u32,
    /// Height of a single glyph in pixels.
    pub font_height: u32,
    /// Left and upper margin of the grid in pixels.
    pub origin: [u32; 2],
    /// [`Shift`] of the ground.
    pub cells: [f32; 2],
    pub growth: f32,
    pub slope: f32,
    pub center: [f32; 2],
    /// Without it every cell stands where it is.
    pub is_gliding: u32,
    pub unused: u32,
}

/// Main World resource holding font rendering configuration.
///
/// Created during plugin initialization with the loaded font atlas handle.
#[derive(Resource)]
pub struct AsciiRenderConfig {
    /// Width of a single glyph in pixels.
    pub font_width: u32,
    /// Height of a single glyph in pixels.
    pub font_height: u32,
    /// Left and upper margin of the grid in pixels.
    pub origin: [u32; 2],
    /// Handle to the font atlas image asset.
    pub font_atlas_handle: Handle<Image>,
}

/// Render World resource containing extracted grid data ready for GPU upload.
///
/// Filled each frame by the extract system, consumed by the prepare system.
/// Data is stored as flat byte arrays matching Rgba8Unorm texture format.
#[derive(Resource)]
pub struct ExtractedAsciiGrid {
    /// Grid width in cells.
    pub width: u32,
    /// Grid height in cells.
    pub height: u32,
    /// See [`super::glyph_atlas::char_data`].
    pub char_data: Vec<u8>,
    /// Foreground color data: 4 bytes per cell (RGBA).
    pub fg_data: Vec<u8>,
    /// Background color data: 4 bytes per cell (RGBA).
    pub bg_data: Vec<u8>,
    /// Width of a single glyph in pixels.
    pub font_width: u32,
    /// Height of a single glyph in pixels.
    pub font_height: u32,
    /// Left and upper margin of the grid in pixels.
    pub origin: [u32; 2],
    /// Set if the pictures have the ground of [`add_layers`] behind them.
    pub shift: Option<Shift>,
}

/// Puts the picture of the ground behind that of the grid, and into the spare channels how the
/// cells of the grid move. The shader explains them. The data has twice as many rows then.
pub fn add_layers(data: &mut ExtractedAsciiGrid, layers: &Layers, extended: &ExtendedCells) {
    let count = (data.width * data.height) as usize;
    let ground = layers.ground.as_ref();
    let ground = ground.filter(|ground| (ground.width, ground.height) == (data.width, data.height));
    let (Some(shift), Some(ground)) = (layers.shift, ground) else {
        return stand_still(data);
    };
    if layers.cells.len() != count {
        return stand_still(data);
    }
    data.shift = Some(shift);
    let (width, height) = (data.width as i32, data.height as i32);
    for (texel, back) in data
        .fg_data
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(data.bg_data.as_chunks_mut::<4>().0.iter_mut())
    {
        (texel[3], back[3]) = (0, 0);
    }
    for (i, layer) in layers.cells.iter().enumerate() {
        match layer {
            Layer::Ground => {}
            Layer::Fixed => data.fg_data[4 * i + 3] = 255,
            Layer::Moving(moved) => {
                data.fg_data[4 * i + 3] = 128;
                for (axis, moved) in moved.iter().enumerate() {
                    let steps = (moved.clamp(-1.0, 1.0) * 127.0).round() + 127.0;
                    data.char_data[4 * i + 2 + axis] = steps as u8;
                }
                let (x, y) = (i as i32 % width, i as i32 / width);
                for y in (y - 1).max(0)..=(y + 1).min(height - 1) {
                    for x in (x - 1).max(0)..=(x + 1).min(width - 1) {
                        data.bg_data[4 * (y * width + x) as usize + 3] = 255;
                    }
                }
            }
        }
    }
    append_chars(&mut data.char_data, ground, extended);
    data.fg_data
        .extend_from_slice(bytemuck::cast_slice(&ground.fg_colors));
    data.bg_data
        .extend_from_slice(bytemuck::cast_slice(&ground.bg_colors));
}

/// The textures keep their size when nothing moves.
fn stand_still(data: &mut ExtractedAsciiGrid) {
    data.shift = None;
    for data in [&mut data.char_data, &mut data.fg_data, &mut data.bg_data] {
        data.resize(2 * data.len(), 0);
    }
}

/// Convert an `AsciiCellGrid` and `AsciiRenderConfig` into GPU-ready byte data.
///
/// - `fg_colors` and `bg_colors` ([u8; 4]) are flattened to contiguous byte arrays.
/// - Font dimensions are copied from the config.
pub fn extract_grid_data(
    grid: &AsciiCellGrid,
    extended: &ExtendedCells,
    config: &AsciiRenderConfig,
) -> ExtractedAsciiGrid {
    let mut data = ExtractedAsciiGrid {
        width: grid.width,
        height: grid.height,
        char_data: Vec::new(),
        fg_data: Vec::new(),
        bg_data: Vec::new(),
        font_width: config.font_width,
        font_height: config.font_height,
        origin: config.origin,
        shift: None,
    };
    data.refill(grid, extended, config);
    data
}

impl ExtractedAsciiGrid {
    pub(super) fn refill(
        &mut self,
        grid: &AsciiCellGrid,
        extended: &ExtendedCells,
        config: &AsciiRenderConfig,
    ) {
        self.width = grid.width;
        self.height = grid.height;
        self.font_width = config.font_width;
        self.font_height = config.font_height;
        self.origin = config.origin;
        self.shift = None;
        // Reserve both planes together. Do not allocate a second grid per frame.
        for bytes in [&mut self.char_data, &mut self.fg_data, &mut self.bg_data] {
            bytes.clear();
            bytes.reserve(8 * grid.char_indices.len());
        }
        append_chars(&mut self.char_data, grid, extended);
        self.fg_data
            .extend_from_slice(bytemuck::cast_slice(&grid.fg_colors));
        self.bg_data
            .extend_from_slice(bytemuck::cast_slice(&grid.bg_colors));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_grid(width: u32, height: u32) -> AsciiCellGrid {
        let cell_count = (width * height) as usize;
        AsciiCellGrid {
            width,
            height,
            char_indices: vec![0; cell_count],
            fg_colors: vec![[0, 0, 0, 255]; cell_count],
            bg_colors: vec![[0, 0, 0, 255]; cell_count],
        }
    }

    fn make_config() -> AsciiRenderConfig {
        AsciiRenderConfig {
            font_width: 10,
            font_height: 16,
            origin: [3, 5],
            font_atlas_handle: Handle::default(),
        }
    }

    #[test]
    fn reuse_grid_after_gliding_and_resize() {
        let mut grid = make_grid(4, 2);
        let mut config = make_config();
        let extended = ExtendedCells::default();
        let mut data = extract_grid_data(&grid, &extended, &config);
        let glyphs = data.char_data.as_ptr();
        let mut ground = grid.clone();
        ground.char_indices[0] = 66;
        let layers = Layers {
            shift: Some(Shift::default()),
            ground: Some(ground),
            cells: vec![Layer::Moving([0.5, 0.25]); 8],
            is_on: true,
        };
        add_layers(&mut data, &layers, &extended);
        assert_eq!(data.char_data[32], 66);
        assert_eq!(data.char_data.as_ptr(), glyphs);
        grid = make_grid(2, 1);
        grid.char_indices[0] = 65;
        config.origin = [7, 9];
        data.refill(&grid, &extended, &config);
        add_layers(&mut data, &layers, &extended);
        assert_eq!(data.char_data.as_ptr(), glyphs);
        assert_eq!(data.char_data.len(), 16);
        assert_eq!(&data.char_data[..4], &[65, 0, 0, 255]);
        assert_eq!(data.origin, config.origin);
        assert!(data.shift.is_none());
        assert_eq!(data.fg_data[3], 255);
    }

    #[test]
    fn extract_2x2_grid_char_data_encoding() {
        let mut grid = make_grid(2, 2);
        grid.char_indices[0] = 65; // 'A'
        grid.char_indices[1] = 0xDB; // Full block (219)
        grid.char_indices[2] = 0xB1; // Medium shade (177)
        grid.char_indices[3] = 32; // Space

        let config = make_config();
        let extracted = extract_grid_data(&grid, &ExtendedCells::default(), &config);

        // 4 cells * 4 bytes = 16 bytes
        assert_eq!(extracted.char_data.len(), 16);

        // Cell 0: A (65) -> R=65, G=0, B=0, A=255
        assert_eq!(extracted.char_data[0], 65);
        assert_eq!(extracted.char_data[1], 0);
        assert_eq!(extracted.char_data[2], 0);
        assert_eq!(extracted.char_data[3], 255);

        // Cell 1: Full block (219) -> R=219, G=0, B=0, A=255
        assert_eq!(extracted.char_data[4], 219);
        assert_eq!(extracted.char_data[5], 0);
        assert_eq!(extracted.char_data[6], 0);
        assert_eq!(extracted.char_data[7], 255);

        // Cell 2: Medium shade (177) -> R=177, G=0, B=0, A=255
        assert_eq!(extracted.char_data[8], 177);

        // Cell 3: Space (32) -> R=32
        assert_eq!(extracted.char_data[12], 32);
    }

    #[test]
    fn extract_2x2_grid_fg_bg_flattening() {
        let mut grid = make_grid(2, 2);
        grid.fg_colors[0] = [255, 128, 0, 255];
        grid.fg_colors[1] = [0, 255, 128, 255];
        grid.bg_colors[0] = [0, 0, 64, 255];
        grid.bg_colors[1] = [64, 0, 0, 255];

        let config = make_config();
        let extracted = extract_grid_data(&grid, &ExtendedCells::default(), &config);

        // FG data: 4 cells * 4 bytes = 16 bytes
        assert_eq!(extracted.fg_data.len(), 16);
        assert_eq!(&extracted.fg_data[0..4], &[255, 128, 0, 255]);
        assert_eq!(&extracted.fg_data[4..8], &[0, 255, 128, 255]);

        // BG data
        assert_eq!(extracted.bg_data.len(), 16);
        assert_eq!(&extracted.bg_data[0..4], &[0, 0, 64, 255]);
        assert_eq!(&extracted.bg_data[4..8], &[64, 0, 0, 255]);
    }

    #[test]
    fn extract_preserves_dimensions_and_font_sizes() {
        let grid = make_grid(2, 2);
        let config = make_config();
        let extracted = extract_grid_data(&grid, &ExtendedCells::default(), &config);

        assert_eq!(extracted.width, 2);
        assert_eq!(extracted.height, 2);
        assert_eq!(extracted.font_width, 10);
        assert_eq!(extracted.font_height, 16);
        assert_eq!(extracted.origin, [3, 5]);
    }

    #[test]
    fn uniforms_have_the_size_of_the_shader() {
        assert_eq!(std::mem::size_of::<AsciiUniforms>(), 48);
    }

    #[test]
    fn uniforms_pod_cast() {
        let uniforms = AsciiUniforms {
            font_width: 10,
            font_height: 16,
            origin: [0; 2],
            cells: [0.0; 2],
            growth: 0.0,
            slope: 0.0,
            center: [0.0; 2],
            is_gliding: 0,
            unused: 0,
        };
        let bytes: &[u8] = bytemuck::bytes_of(&uniforms);
        assert_eq!(bytes.len(), 48);
        // First 4 bytes: font_width = 10 (little-endian)
        assert_eq!(bytes[0], 10);
        assert_eq!(bytes[1], 0);
        assert_eq!(bytes[2], 0);
        assert_eq!(bytes[3], 0);
        // Next 4 bytes: font_height = 16 (little-endian)
        assert_eq!(bytes[4], 16);
        assert_eq!(bytes[5], 0);
        assert_eq!(bytes[6], 0);
        assert_eq!(bytes[7], 0);
    }
}
