//! The editor as its window shows it: the map, the tools, the panels beside them and the
//! questions that wait for an answer. What draws it and where the input comes from is not here.

use std::collections::VecDeque;

use crate::automatic::Rule;
use crate::bake::Bake;
use crate::canvas::{Canvas, Cell, Rect};
use crate::fonts::Fonts;
use crate::materials::Rgb;
use crate::panels::dialog::FileDialog;
use crate::panels::look::LookPanel;
use crate::panels::place::PlacePanel;
use crate::remote::write_out;
use crate::session::Editor;
use crate::tools::{Free, Hover, Mode, Tools};
use crate::widgets::{Input, Key, TEXT, Ui};
use crate::window::{GlyphPanel, Request};
use crate::world::InstId;

/// The sidebar is at most this many pixels wide and at most this part of the window.
const SIDEBAR: (i32, f32) = (420, 0.45);
/// Number of a tab in `GlyphPanel` by its place.
const TAB_NUMBERS: [i32; 8] = [1, 0, 2, 3, 4, 5, 6, 7];

/// Frame of the game while it gets the keys.
const FOCUSED: Rgb = [255, 220, 120];

/// How the window lies on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Full,
    Normal,
    /// Without a frame.
    Pure,
    /// As it is now, but no longer as large as the screen.
    Keep,
}

/// Something that the renderer of the map shows in a panel.
#[derive(Debug, Clone, PartialEq)]
pub enum Subject {
    Mesh(String),
    Sprite {
        name: String,
        anim: i32,
        frame: i32,
        yaw: f32,
    },
    /// Terrain with slopes in the active material and the ones after it.
    Terrain(u8),
    /// The player with a skin.
    Skin(u16),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub subject: Subject,
    pub size: [i32; 2],
    /// By rows, from the top.
    pub cells: Vec<Cell>,
}

/// The game that runs in a panel.
#[derive(Debug, Clone, Default)]
pub struct GamePanel {
    pub place: Rect,
    /// Whether it gets the keys.
    pub focused: bool,
    /// As large as the panel without its frame.
    pub cells: Vec<Cell>,
    /// Follows the mouse by its title from this place.
    drag: Option<[i32; 2]>,
}

impl GamePanel {
    /// Its first frame has nothing to show.
    pub fn new(place: Rect) -> Self {
        Self {
            place,
            focused: true,
            ..Self::default()
        }
    }
}

/// What a question is about.
#[derive(Debug, Clone, Copy)]
pub enum Confirmed {
    New,
    CastShadows,
    Elevate {
        rule: Rule,
        overwrite: bool,
    },
    ClearElevation,
    Texture {
        rule: Rule,
        material: u8,
        overwrite: bool,
    },
    Bake(Bake),
    DeleteMeshes,
    DeleteGenerators,
}

/// Numbers of the last frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub patches: usize,
    pub meshes: usize,
    pub render_time: std::time::Duration,
    /// Snow of the weather.
    pub intensity: f32,
    pub particles: usize,
}

/// How the map is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    /// Use only colors of the active palette.
    pub palettized: bool,
    pub inverted: bool,
    /// Lowest and highest shade that is shown, for all elevations and for each.
    pub contrast: [i32; 2],
    pub row_contrast: [[i32; 2]; 4],
}

impl Default for Display {
    fn default() -> Self {
        Self {
            palettized: false,
            inverted: false,
            contrast: [0, 15],
            row_contrast: [[0, 15]; 4],
        }
    }
}

impl Display {
    pub fn shade(&self, elevation: usize, shade: usize) -> usize {
        let [low, high] = self.contrast;
        let [row_low, row_high] = self.row_contrast[elevation];
        let shade = (shade as i32).clamp(low, high.max(low));
        shade.clamp(row_low, row_high.max(row_low)) as usize
    }
}

/// A mouse that commands move.
#[derive(Debug, Clone, Copy)]
struct FakeMouse {
    at: [i32; 2],
    down: bool,
}

#[derive(Debug)]
pub struct Workbench {
    pub editor: Editor,
    pub ui: Ui,
    pub tools: Tools,
    pub hover: Hover,
    pub fonts: Fonts,
    pub display: Display,
    pub stats: Stats,
    pub game: Option<GamePanel>,
    /// What the window has to do.
    pub requests: Vec<Request>,
    pub window_mode: Option<WindowMode>,
    /// The shadows of all things on the terrain have to be drawn anew.
    pub cast_shadows: bool,
    /// Enemies come out of their generators in the game.
    pub enemies: bool,
    /// Skins whose sprites are there.
    pub skins: Vec<(&'static str, u16)>,
    /// What the panels show, and what they asked for in the last frame.
    pub pictures: Vec<Picture>,
    pub wanted: Vec<(Subject, [i32; 2])>,
    pub glyph_panel: GlyphPanel,
    /// Place of the tab in the sidebar.
    pub tab: usize,
    pub(crate) look: LookPanel,
    pub(crate) place: PlacePanel,
    pub(crate) dialog: Option<FileDialog>,
    pub(crate) sprite_filter: String,
    /// The line of the list of instances that was clicked last.
    pub(crate) listed: Option<InstId>,
    confirm: Option<(&'static str, Confirmed)>,
    fake_mouse: VecDeque<FakeMouse>,
}

/// Columns that the sidebar covers.
pub fn sidebar_width(input: &Input) -> i32 {
    let [width, _] = input.pixels();
    let width = (width * SIDEBAR.1).min(SIDEBAR.0 as f32);
    width as i32 / input.cell[0].max(1)
}

impl Workbench {
    pub fn new(editor: Editor) -> Self {
        Self {
            fonts: Fonts::load(&editor.document.library),
            editor,
            ui: Ui::default(),
            tools: Tools::default(),
            hover: Hover::default(),
            display: Display::default(),
            stats: Stats::default(),
            game: None,
            requests: Vec::new(),
            window_mode: None,
            cast_shadows: false,
            enemies: true,
            skins: Vec::new(),
            pictures: Vec::new(),
            wanted: Vec::new(),
            glyph_panel: GlyphPanel::default(),
            tab: 0,
            look: LookPanel::default(),
            place: PlacePanel::default(),
            dialog: None,
            sprite_filter: String::new(),
            listed: None,
            confirm: None,
            fake_mouse: VecDeque::new(),
        }
    }

    /// Do what the user wants and draw the panels on `ui.canvas`.
    pub fn frame(&mut self, mut input: Input) {
        if let Some(fake) = self.fake_mouse.pop_front() {
            input.mouse = Some(fake.at.map(|v| v as f32));
            (input.left, input.right, input.middle) = (fake.down, false, false);
        }
        self.wanted.clear();
        let mut ui = std::mem::take(&mut self.ui);
        ui.begin(input, self.tools.is_busy());
        self.sidebar(&mut ui);
        self.game_panel(&mut ui);
        self.file_dialog(&mut ui);
        self.question(&mut ui);
        let free = Free {
            mouse: !ui.has_mouse(),
            keyboard: !ui.has_keyboard() && !self.game.as_ref().is_some_and(|game| game.focused),
        };
        ui.end();
        self.hover = self.tools.update(&mut self.editor, &ui.input, free);
        self.ui = ui;
    }

    /// Let commands click somewhere, given in pixels.
    pub fn click(&mut self, at: [i32; 2]) {
        for down in [false, true, false] {
            self.fake_mouse.push_back(FakeMouse { at, down });
        }
    }

    pub fn drag(&mut self, from: [i32; 2], to: [i32; 2], steps: i32) {
        let mut push = |at, down| self.fake_mouse.push_back(FakeMouse { at, down });
        push(from, false);
        push(from, true);
        for step in 1..=steps {
            let at = [0, 1].map(|i| {
                let way = i64::from(to[i] - from[i]) * i64::from(step) / i64::from(steps);
                from[i] + way as i32
            });
            push(at, true);
        }
        push(to, false);
    }

    /// Whether commands still move the mouse.
    pub fn is_faked(&self) -> bool {
        !self.fake_mouse.is_empty()
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let [_, rows] = ui.input.size;
        let width = sidebar_width(&ui.input);
        self.glyph_panel = GlyphPanel {
            tab: TAB_NUMBERS[self.tab],
            frames: self.glyph_panel.frames,
            ..GlyphPanel::default()
        };
        ui.panel("sidebar", Rect::new(0, 0, width, rows), |ui| {
            let tabs = [
                "EDIT", "VIEW", "SPRITE", "MESH", "INST", "FONT", "SKIN", "INFO",
            ];
            ui.tabs(&tabs, &mut self.tab);
            ui.separator();
            let rows = ui.rows_left();
            ui.scoped(self.tab, |ui| {
                ui.list("content", rows, |ui| match self.tab {
                    0 => self.edit_tab(ui),
                    1 => self.view_tab(ui),
                    2 => self.sprite_tab(ui),
                    3 => {
                        ui.dim("LEGACY");
                        ui.dim("Use EDIT -> Mesh for mesh browsing and placement controls.");
                    }
                    4 => self.instance_tab(ui),
                    5 => {
                        ui.dim("LEGACY");
                        ui.dim("Use EDIT -> Character for fonts and glyphs.");
                    }
                    6 => self.skin_tab(ui),
                    _ => self.info_tab(ui),
                });
            });
        });
    }

    fn edit_tab(&mut self, ui: &mut Ui) {
        self.undo_section(ui);
        self.character_section(ui);
        self.material_section(ui);
        self.palette_section(ui);
        self.options_section(ui);
        self.mesh_section(ui);
        self.brush_section(ui);
    }

    /// The game with what it shows, and whether it gets the keys.
    fn game_panel(&mut self, ui: &mut Ui) {
        let Some(mut game) = self.game.take() else {
            return;
        };
        let inside = game.place.inner();
        let title = Rect {
            h: 1,
            w: game.place.w - 6,
            ..game.place
        };
        let cells = std::mem::take(&mut game.cells);
        let open = ui.window("TERM++", game.place, |ui| {
            let response = ui.picture(inside.w, inside.h, &cells);
            if response.pressed {
                game.focused = true;
            }
        });
        let grabbed = ui.grab("TERM++ title", title);
        if let Some(mouse) = grabbed {
            let from = *game.drag.get_or_insert(mouse);
            let [columns, rows] = ui.input.size;
            let x = game.place.x + mouse[0] - from[0];
            let y = game.place.y + mouse[1] - from[1];
            game.place.x = x.clamp(0, (columns - 8).max(0));
            game.place.y = y.clamp(0, (rows - 1).max(0));
            game.drag = Some(mouse);
            game.focused = true;
        } else {
            game.drag = None;
        }
        if ui.pressed_outside(game.place) {
            game.focused = false;
        }
        if game.focused {
            ui.canvas.recolor_frame(game.place, FOCUSED);
        }
        game.cells = cells;
        if open {
            self.game = Some(game);
        }
    }

    pub(crate) fn ask(&mut self, question: &'static str, about: Confirmed) {
        self.confirm = Some((question, about));
    }

    fn question(&mut self, ui: &mut Ui) {
        let Some((question, about)) = self.confirm else {
            return;
        };
        let [columns, rows] = ui.input.size;
        let width = (question.len() as i32 + 4).min(columns);
        let place = Rect::new((columns - width) / 2, rows / 3, width, 6);
        ui.modal = Some("Confirm");
        let mut answer = None;
        let open = ui.window("Confirm", place, |ui| {
            ui.wrapped(TEXT, question);
            if ui.button("OK") {
                answer = Some(true);
            }
            ui.same_line();
            if ui.button("Cancel") {
                answer = Some(false);
            }
        });
        if ui.input.pressed(Key::Enter) {
            answer = Some(true);
        }
        if ui.input.pressed(Key::Escape) || !open {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.confirm = None;
            ui.modal = None;
            if yes {
                self.carry_out(about);
            }
        }
    }

    fn carry_out(&mut self, about: Confirmed) {
        let editor = &mut self.editor;
        match about {
            Confirmed::New => editor.clear(),
            Confirmed::CastShadows => self.cast_shadows = true,
            Confirmed::Elevate { rule, overwrite } => editor.document.elevate_by(rule, overwrite),
            Confirmed::ClearElevation => editor.document.clear_elevation(),
            Confirmed::Texture {
                rule,
                material,
                overwrite,
            } => editor.document.texture_by(rule, material, overwrite),
            Confirmed::Bake(bake) => {
                for mesh in editor.document.bake(&bake) {
                    write_out(&format!(
                        "[EDITOR] Baked {}: footprint={} above_baseline={} at_baseline={}\n",
                        mesh.name, mesh.footprint, mesh.above_baseline, mesh.at_baseline
                    ));
                }
            }
            Confirmed::DeleteMeshes => editor.delete_meshes(),
            Confirmed::DeleteGenerators => editor.document.edit_generators(Vec::clear),
        }
    }

    /// Show something that the renderer draws, if it has done so already.
    pub(crate) fn show(&mut self, ui: &mut Ui, subject: Subject, size: [i32; 2]) {
        let known = self
            .pictures
            .iter()
            .find(|picture| picture.subject == subject && picture.size == size);
        ui.picture(size[0], size[1], known.map_or(&[], |known| &known.cells));
        self.wanted.push((subject, size));
    }

    /// Use the tool of a tab, unless meshes are placed until that is ended.
    pub(crate) fn set_mode(&mut self, mode: Mode) {
        if !self.place.placing_meshes {
            self.tools.mode = mode;
        }
    }

    /// Start with the list of sprites.
    pub fn show_sprites(&mut self) {
        self.tab = 2;
        self.tools.mode = Mode::Sprite;
    }

    /// Place this sprite, given by its name or a file. Tells whether it could be read.
    pub fn activate_sprite(&mut self, sprite: &str) -> bool {
        let sprite = self.editor.read_sprite(sprite);
        let is_known = sprite.is_ok();
        if let Ok(name) = sprite {
            self.editor.set_sprite(Some(name));
            self.tools.mode = Mode::Sprite;
        }
        is_known
    }

    /// The canvas with the panels.
    pub fn canvas(&self) -> &Canvas {
        &self.ui.canvas
    }
}
