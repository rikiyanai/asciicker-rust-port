//! What commands can ask the window of the editor for.

use std::path::PathBuf;

use crate::session::Editor;

/// Something that happens with the next frames.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Click([i32; 2]),
    Drag {
        from: [i32; 2],
        to: [i32; 2],
        steps: i32,
    },
    /// Save the window as an image.
    Capture(PathBuf),
    /// Save the map without the panels, and how one looks at it, in a folder.
    CaptureMap {
        folder: PathBuf,
        quit: bool,
    },
    /// Save the window in a folder.
    CaptureWindow(PathBuf),
    /// Open the game on this map.
    Play,
}

/// A button on the screen: `[x0, y0, x1, y1]` in pixels.
pub type Rect = [i32; 4];

/// Where the panels for extended glyphs are, as far as they are visible.
#[derive(Debug, Clone)]
pub struct GlyphPanel {
    /// Number of the sidebar's tab, or -1 before it was shown.
    pub tab: i32,
    /// How many frames have shown the panel.
    pub frames: u32,
    pub presets: Vec<Option<Rect>>,
    pub first_glyph: Option<(u32, Rect)>,
    pub fill: Option<Rect>,
}

impl Default for GlyphPanel {
    fn default() -> Self {
        Self {
            tab: -1,
            frames: 0,
            presets: Vec::new(),
            first_glyph: None,
            fill: None,
        }
    }
}

pub trait Window {
    /// Of the view, in pixels.
    fn size(&self) -> [f32; 2] {
        [800.0, 600.0]
    }

    /// Returns false if it can not be done.
    fn request(&mut self, _request: Request) -> bool {
        false
    }

    /// The map as the game draws it: glyph, foreground and background of each cell.
    fn render(&mut self, _editor: &Editor, _size: [usize; 2]) -> Option<Vec<[u8; 3]>> {
        None
    }

    /// Let the player of the game walk forwards for a while and tell where that leads.
    fn walk(&mut self, _editor: &Editor) -> Option<String> {
        None
    }

    fn glyph_panel(&self) -> GlyphPanel {
        GlyphPanel::default()
    }
}

/// For scripts that run without a window.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWindow;

impl Window for NoWindow {}
