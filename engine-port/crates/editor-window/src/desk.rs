//! The editor with all that it needs, but without a window: commands and input go in, cells come
//! out.

use std::io;
use std::path::{Path, PathBuf};

use asciicker_editor::canvas::{Cell, Rect};
use asciicker_editor::math::HEIGHT_SCALE;
use asciicker_editor::remote::{Command, Remote, write_out};
use asciicker_editor::session::Editor;
use asciicker_editor::widgets::Input;
use asciicker_editor::window::{GlyphPanel, Request, Window};
use asciicker_editor::workbench::{GamePanel, Workbench};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_sim::a3d::{HEIGHT_CELLS, VISUAL_CELLS};
use asciicker_sim::skins::Skins;
use bevy::input::ButtonState;
use bevy::input::mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::prelude::{Entity, Vec2};
use bevy::window::{CursorMoved, WindowEvent, WindowFocused};
use image::{ImageFormat, RgbImage};
use serde_json::json;

use crate::game::{self, Game};
use crate::scene::{Scene, skin_sheet};
use crate::sheet::Sheet;

/// Commands that may come before the next picture.
const COMMANDS_AT_ONCE: usize = 64;
/// Size of the game with its frame, in cells.
const GAME_SIZE: [i32; 2] = [100, 60];

pub struct Desk {
    pub bench: Workbench,
    pub remote: Remote,
    /// Size of the window.
    pub pixels: [u32; 2],
    /// Whether the editor has to end.
    pub is_done: bool,
    scene: Scene,
    game: Option<Game>,
    /// The folder with the fonts and the rest.
    assets: PathBuf,
    /// The active font, with its place in the list and the revision that it shows.
    sheet: Option<(Sheet, (usize, u64))>,
    /// As they were in the last frame.
    input: Input,
    /// What the game knows of the mouse and the keyboard.
    given: Given,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Given {
    is_focused: bool,
    mouse: [i32; 2],
    /// Left, right and middle.
    buttons: [bool; 3],
}

/// What commands can reach besides the editor itself.
struct Port<'a> {
    scene: &'a mut Scene,
    panel: GlyphPanel,
    size: [f32; 2],
    requests: Vec<Request>,
}

impl Window for Port<'_> {
    fn size(&self) -> [f32; 2] {
        self.size
    }

    fn request(&mut self, request: Request) -> bool {
        self.requests.push(request);
        true
    }

    fn render(&mut self, editor: &Editor, size: [usize; 2]) -> Option<Vec<[u8; 3]>> {
        Some(self.scene.game_cells(editor, size))
    }

    fn walk(&mut self, editor: &Editor) -> Option<String> {
        self.scene.follow(editor, &Default::default());
        Some(game::walk(editor, self.scene))
    }

    fn glyph_panel(&self) -> GlyphPanel {
        self.panel.clone()
    }
}

impl Desk {
    pub fn new(editor: Editor, assets: &Path, pixels: [u32; 2]) -> Self {
        let mut bench = Workbench::new(editor);
        let has_sheet = |name: &String| assets.join("sprites").join(format!("{name}.xp")).is_file();
        let skins = Skins::built_in().choices();
        let skins = skins.map(|(alias, skin)| (alias, skin.profile));
        let is_there = |profile| skin_sheet(profile).as_ref().is_some_and(has_sheet);
        bench.skins = skins.filter(|(_, profile)| is_there(*profile)).collect();
        let mut desk = Self {
            bench,
            remote: Remote::default(),
            pixels,
            is_done: false,
            scene: Scene::default(),
            game: None,
            assets: assets.to_path_buf(),
            sheet: None,
            input: Input::default(),
            given: Given::default(),
        };
        desk.fit();
        desk
    }

    /// Fit the cells to the window and the font.
    fn fit(&mut self) {
        let fonts = &self.bench.fonts;
        let version = (fonts.active, fonts.revision);
        if self.sheet_version() != Some(version)
            && let Some(font) = fonts.font()
        {
            self.sheet = Some((Sheet::new(font, &self.assets), version));
        }
        let glyph = self.sheet().map_or([1; 2], |sheet| sheet.glyph);
        self.input.cell = glyph.map(|v| v as i32);
        self.input.size = [0, 1].map(|i| (self.pixels[i] as i32 / self.input.cell[i]).max(1));
    }

    pub fn sheet(&self) -> Option<&Sheet> {
        self.sheet.as_ref().map(|(sheet, _)| sheet)
    }

    /// Differs from that of all other sheets.
    pub fn sheet_version(&self) -> Option<(usize, u64)> {
        self.sheet.as_ref().map(|(_, version)| *version)
    }

    /// Size of the window in cells.
    pub fn size(&self) -> [i32; 2] {
        self.input.size
    }

    /// One frame. The size in `input` does not count. Returns the cells by rows, from the top.
    pub fn frame(&mut self, input: Input, events: Vec<WindowEvent>) -> Vec<Cell> {
        self.fit();
        self.input = Input {
            size: self.input.size,
            cell: self.input.cell,
            ..input
        };
        for _ in 0..COMMANDS_AT_ONCE {
            let Some(command) = self.remote.next() else {
                break;
            };
            self.answer(command);
        }
        self.bench.frame(self.input.clone());
        self.carry_out();
        self.play(events);
        self.show()
    }

    pub fn answer(&mut self, command: Command) {
        match self.command(&command.line) {
            Some(output) => command.answer(&output),
            None => {
                command.answer("");
                self.is_done = true;
            }
        }
    }

    /// Do what a line says and return all that it writes. `None` if the editor has to end.
    pub fn command(&mut self, line: &str) -> Option<String> {
        let mut port = Port {
            size: self.input.pixels(),
            panel: self.bench.glyph_panel.clone(),
            scene: &mut self.scene,
            requests: Vec::new(),
        };
        let mut output = self.bench.editor.command(line, &mut port)?;
        for request in port.requests {
            output += &self.request(request);
        }
        Some(output)
    }

    /// Requests of commands are done at once, so that the next command finds them done.
    fn request(&mut self, request: Request) -> String {
        match request {
            Request::Click(at) => {
                self.bench.click(at);
                self.move_mouse();
                String::new()
            }
            Request::Drag { from, to, steps } => {
                self.bench.drag(from, to, steps);
                let events = self.move_mouse();
                format!("[MCP] DragProbeResult: raw_events={events} consumed={events}\n")
            }
            Request::Capture(path) => {
                let done = self.capture().and_then(|image| {
                    save(&image, &path, ImageFormat::Pnm)?;
                    Ok(image)
                });
                report("CAPTURE_FRAME", &path, "", done)
            }
            Request::CaptureWindow(folder) => {
                let path = folder.join("ui_frame.png");
                let done = self.capture().and_then(|image| {
                    save(&image, &path, ImageFormat::Png)?;
                    Ok(image)
                });
                report("CAPTURE_UI_FRAME", &path, "", done)
            }
            Request::CaptureMap { folder, quit } => {
                self.is_done |= quit;
                let path = folder.join("frame.png");
                let done = self.capture_map(&folder, &path);
                report("CAPTURE_CLEAN_FRAME", &path, " + camera.json", done)
            }
            Request::Play => match self.open_game() {
                Ok(()) => String::new(),
                Err(error) => format!("[MCP] Error: {error}\n"),
            },
        }
    }

    /// Let commands move the mouse until they are done with it. Returns the number of events.
    fn move_mouse(&mut self) -> usize {
        let mut events = 0;
        let idle = Input {
            time: self.input.time,
            size: self.input.size,
            cell: self.input.cell,
            ..Input::default()
        };
        while self.bench.is_faked() {
            self.bench.frame(idle.clone());
            self.carry_out();
            events += 1;
        }
        events
    }

    /// Do what the panels want.
    fn carry_out(&mut self) {
        for request in std::mem::take(&mut self.bench.requests) {
            let output = self.request(request);
            write_out(&output);
        }
        if std::mem::take(&mut self.bench.cast_shadows)
            && !self.scene.cast_shadows(&self.bench.editor)
        {
            write_out("[EDITOR] The sun is below the ground, nothing has a shadow.\n");
        }
    }

    fn open_game(&mut self) -> Result<(), String> {
        let [columns, rows] = self.input.size;
        let left = asciicker_editor::workbench::sidebar_width(&self.input);
        let w = GAME_SIZE[0].min(columns - left).max(20);
        let h = GAME_SIZE[1].min(rows).max(10);
        let place = Rect::new(columns - w, (rows - h) / 2, w, h);
        let inside = place.inner();
        let game = Game::new(&self.bench.editor, self.bench.enemies, [inside.w, inside.h]);
        self.game = Some(game.map_err(|error| error.to_string())?);
        self.bench.game = Some(GamePanel::new(place));
        Ok(())
    }

    /// Let the game go on. `keys` are for it if its panel is focused.
    fn play(&mut self, keys: Vec<WindowEvent>) {
        let (Some(panel), Some(game)) = (&mut self.bench.game, &mut self.game) else {
            self.game = None;
            self.bench.game = None;
            self.given = Given::default();
            return;
        };
        let mut events = Vec::new();
        let given = give(&self.input, panel, self.given, &mut events);
        if panel.focused {
            events.extend(keys);
            // Who plays wants to play on the map as it is now.
            if let Err(error) = game.follow(&self.bench.editor, self.bench.enemies) {
                write_out(&format!("[EDITOR] {error}\n"));
            }
        }
        self.given = given;
        panel.cells = game.update(&mut self.bench.editor, events);
        self.bench.stats.intensity = game.weather().intensity();
        self.bench.stats.particles = game.weather().flakes();
    }

    /// The terrain as it was drawn last.
    pub fn terrain(&self) -> &RuntimeTerrain {
        self.scene.runtime().0
    }

    /// Meshes and sprites on the map as it was drawn last.
    pub fn instances(&self) -> usize {
        self.scene.runtime().1.instances.len()
    }

    pub fn game(&self) -> Option<&Game> {
        self.game.as_ref()
    }

    /// The map with everything over it.
    fn show(&mut self) -> Vec<Cell> {
        let Input { size, cell, .. } = self.input;
        let mut cells = self.scene.show(&mut self.bench, size, cell);
        for canvas in [&self.bench.overlay(), self.bench.canvas()] {
            for (below, above) in cells.iter_mut().zip(canvas.cells()) {
                if let Some(above) = above {
                    *below = Cell {
                        bg: above.bg.or(below.bg),
                        ..*above
                    };
                }
            }
        }
        cells
    }

    fn capture(&mut self) -> io::Result<RgbImage> {
        self.fit();
        // The panels may not have been drawn yet or show what was there before the command.
        let idle = Input {
            keys: Vec::new(),
            text: String::new(),
            wheel: 0.0,
            ..self.input.clone()
        };
        self.bench.frame(idle);
        let cells = self.show();
        self.picture(&cells)
    }

    fn picture(&self, cells: &[Cell]) -> io::Result<RgbImage> {
        let sheet = self.sheet().ok_or(io::ErrorKind::NotFound)?;
        Ok(sheet.image(cells, self.input.size[0]))
    }

    fn capture_map(&mut self, folder: &Path, path: &Path) -> io::Result<RgbImage> {
        self.fit();
        let Input { size, cell, .. } = self.input;
        let cells = self.scene.show_clean(&mut self.bench, size, cell);
        let image = self.picture(&cells)?;
        save(&image, path, ImageFormat::Png)?;
        let text = serde_json::to_string_pretty(&self.camera())?;
        std::fs::write(folder.join("frame.camera.json"), text + "\n")?;
        Ok(image)
    }

    /// Where the camera is, for programs that put something on the captured map.
    fn camera(&self) -> serde_json::Value {
        let editor = &self.bench.editor;
        let view = &editor.view;
        let pixels = self.input.pixels();
        let earth = editor.projection.unwrap_or_default();
        json!({
            "tm": view.matrix(pixels),
            "viewport_px": pixels.map(|v| v as i32),
            "display_size": pixels,
            "dpi_scale": [1.0, 1.0],
            "pos": view.pos,
            "yaw": view.yaw,
            "pitch": view.pitch,
            "font_size": view.zoom,
            "z_scale": 1.0 / f64::from(HEIGHT_SCALE),
            "HEIGHT_SCALE": HEIGHT_SCALE,
            "HEIGHT_CELLS": HEIGHT_CELLS,
            "VISUAL_CELLS": VISUAL_CELLS,
            // Every capture shows all of the terrain.
            "overview": {"mode": false, "tiles": 0, "dirty_remaining": 0},
            "osm": {
                "valid": editor.projection.is_some(),
                "scene_lat": earth.scene_lat,
                "scene_lon": earth.scene_lon,
                "content_scale": earth.content_scale,
                "shift": [earth.terrain_shift.x, earth.terrain_shift.y],
                "cal": [earth.calibration_offset_x, earth.calibration_offset_y],
            },
            "map_path": editor.path.as_deref().unwrap_or(Path::new("")).to_string_lossy(),
        })
    }
}

/// What the mouse does in the panel of the game, whose window has a pixel for each cell.
fn give(input: &Input, panel: &GamePanel, before: Given, events: &mut Vec<WindowEvent>) -> Given {
    let window = Entity::PLACEHOLDER;
    let inside = panel.place.inner();
    let mut now = Given {
        is_focused: panel.focused,
        ..before
    };
    if now.is_focused != before.is_focused {
        let focused = now.is_focused;
        events.push(WindowFocused { window, focused }.into());
    }
    let mouse = input.mouse.filter(|_| now.is_focused).map(|mouse| {
        let cell = [0, 1].map(|i| (mouse[i] / input.cell[i] as f32).floor() as i32);
        [cell[0] - inside.x, cell[1] - inside.y]
    });
    let is_inside =
        mouse.is_some_and(|[x, y]| (0..inside.w).contains(&x) && (0..inside.h).contains(&y));
    if let Some(mouse) = mouse
        && mouse != before.mouse
    {
        now.mouse = mouse;
        let position = Vec2::from_array(mouse.map(|v| v as f32 + 0.5));
        let delta = None;
        events.push(
            CursorMoved {
                window,
                position,
                delta,
            }
            .into(),
        );
    }
    let buttons = [
        (input.left, MouseButton::Left),
        (input.right, MouseButton::Right),
        (input.middle, MouseButton::Middle),
    ];
    for (i, (is_down, button)) in buttons.into_iter().enumerate() {
        // A button that went down elsewhere means something else.
        now.buttons[i] = is_down && now.is_focused && (before.buttons[i] || is_inside);
        if now.buttons[i] != before.buttons[i] {
            let state = match now.buttons[i] {
                true => ButtonState::Pressed,
                false => ButtonState::Released,
            };
            events.push(
                MouseButtonInput {
                    button,
                    state,
                    window,
                }
                .into(),
            );
        }
    }
    if is_inside && input.wheel != 0.0 {
        events.push(
            MouseWheel {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: input.wheel,
                window,
            }
            .into(),
        );
    }
    now
}

fn save(image: &RgbImage, path: &Path, format: ImageFormat) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if format == ImageFormat::Pnm {
        let mut data = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
        data.extend_from_slice(image.as_raw());
        return std::fs::write(path, data);
    }
    image
        .save_with_format(path, format)
        .map_err(io::Error::other)
}

fn report(command: &str, path: &Path, more: &str, done: io::Result<RgbImage>) -> String {
    let path = path.display();
    match done {
        Ok(image) => {
            let (w, h) = image.dimensions();
            format!("[MCP] {command}: {w}x{h} -> {path}{more}\n")
        }
        Err(error) => format!("[MCP] Error: {command} {path}: {error}\n"),
    }
}
