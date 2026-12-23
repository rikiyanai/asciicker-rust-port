//! The editor as its window shows it. It gets the input of each frame and draws the panels;
//! where the input comes from and where the pixels go is not here.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use asciicker_editor::canvas::{Canvas, Cell, Rect};
use asciicker_editor::widgets::{DIM, Input, Key, NOTICE, Response, TEXT, TITLE, Ui};
use asciicker_viewer::Result;
use asciicker_viewer::cli::CONTRACT_DATA;
use asciicker_viewer::contract::Contract;
use asciicker_viewer::data_file;
use asciicker_viewer::sheet::{Rgb, Sheet};

use crate::cells::{CellEditor, Wish};
use crate::dialogs::Dialog;
use crate::document::Document;
use crate::edit::{Parts, fill, replace, rotate, spanning};
use crate::frames::{Grid, Place};
use crate::import::doubt;
use crate::picture::{FIRST_DRAWN, FONT, GLYPH, Picture, View};

const TOOLBAR: i32 = 2;
const STATUS: i32 = 1;
const SIDEBAR: i32 = 24;
const ZOOM: std::ops::RangeInclusive<i32> = 1..=8;
/// Seconds between two frames of an animation.
const FRAME_TIME: f64 = 0.1;
/// Pixels: the black square with the animation, and how high its frames are.
const PREVIEW: usize = 17 * GLYPH;
const PREVIEW_HEIGHT: usize = 150;

const EMPTY: Rgb = [0x20; 3];
const GRID: Rgb = [0, 255, 0];
/// Cells with such a glyph show a part of a picture; the rest of the number says which.
const FIRST_PICTURE: u32 = 1 << 16;

/// Pictures between the glyphs of a canvas.
#[derive(Debug, Default)]
pub struct Pictures(Vec<(Rect, Rc<Picture>)>);

impl Pictures {
    pub fn show(&mut self, ui: &mut Ui, picture: impl Into<Rc<Picture>>) -> Response {
        let picture = picture.into();
        let [w, h] = picture.size.map(|size| size.div_ceil(GLYPH) as i32);
        let cell = Cell {
            glyph: FIRST_PICTURE + self.0.len() as u32,
            fg: TEXT,
            bg: None,
        };
        let response = ui.picture(w, h, &vec![cell; (w * h) as usize]);
        self.0.push((response.rect, picture));
        response
    }

    /// The pixel of a picture that the mouse is at. It may be outside.
    pub fn mouse(&self, ui: &Ui, response: &Response) -> Option<[i32; 2]> {
        let mouse = ui.input.mouse?;
        let start = [response.rect.x, response.rect.y];
        Some([0, 1].map(|i| mouse[i].floor() as i32 - start[i] * GLYPH as i32))
    }

    /// All pixels of the window.
    pub fn compose(&self, canvas: &Canvas) -> Picture {
        let [columns, rows] = canvas.size();
        let mut all = Picture::new([columns, rows].map(|size| size as usize * GLYPH), [0; 3]);
        for (i, cell) in (0..).zip(canvas.cells()) {
            let Some(cell) = cell else { continue };
            let [x, y] = [i % columns, i / columns];
            let start = [x, y].map(|v| v as usize * GLYPH);
            let picture = cell.glyph.checked_sub(FIRST_PICTURE);
            let picture = picture.and_then(|i| self.0.get(i as usize));
            let part = picture.map(|(place, picture)| {
                let from = [x - place.x, y - place.y].map(|v| v as usize * GLYPH);
                (from, picture)
            });
            let glyph = u8::try_from(cell.glyph).unwrap_or(b' ');
            for dy in 0..GLYPH {
                for dx in 0..GLYPH {
                    let color = match part {
                        Some((from, picture)) => picture.get(from[0] + dx, from[1] + dy),
                        None if FONT.pixel(glyph, [dx, dy]) => Some(cell.fg),
                        None => cell.bg,
                    };
                    all.set(start[0] + dx, start[1] + dy, color.unwrap_or_default());
                }
            }
        }
        all
    }
}

/// What waits until unsaved changes are saved or given up.
#[derive(Debug, Clone)]
pub enum Next {
    Open(PathBuf),
    Show(Sheet, String),
    Quit,
}

#[derive(Debug, Default)]
struct Animation {
    is_running: bool,
    place: Place,
    /// When the next frame is due.
    next: f64,
    picture: Option<Picture>,
}

#[derive(Debug, Default)]
pub struct App {
    pub ui: Ui,
    pub pictures: Pictures,
    pub document: Option<Document>,
    contract: Option<Contract>,
    /// Name to save a sheet without a file with.
    pub(crate) name: String,
    pub visible: Vec<bool>,
    /// The layer that is edited.
    pub layer: usize,
    pub zoom: i32,
    /// The first pixel of the zoomed sheet that is shown.
    pub scroll: [i32; 2],
    pub is_selecting: bool,
    pub selection: Option<Rect>,
    /// Where the selection started, as long as it is dragged.
    corner: Option<[i32; 2]>,
    /// The last one is in front.
    pub editors: Vec<CellEditor>,
    opened: u32,
    animation: Animation,
    pub(crate) dialog: Option<Dialog>,
    pub message: String,
    pub quit: bool,
}

impl App {
    pub fn new() -> Self {
        // Without the file no sheet has a contract.
        let contract = Contract::read(&data_file(CONTRACT_DATA)).ok();
        Self {
            contract,
            zoom: 2,
            layer: 1,
            message: "Open a sheet, or drop its file here.".into(),
            ..Self::default()
        }
    }

    pub fn title(&self) -> String {
        let Some(document) = &self.document else {
            return "Asciicker XP Tool".into();
        };
        let mark = if document.is_changed() { "*" } else { "" };
        let path = document.path.as_deref();
        let name = path.map_or_else(|| self.name.clone(), |path| path.display().to_string());
        format!("Asciicker XP Tool - {name}{mark}")
    }

    /// Show the error if there is one.
    pub(crate) fn tell<T>(&mut self, result: Result<T>) -> Option<T> {
        result
            .inspect_err(|error| self.message = format!("Error: {error}"))
            .ok()
    }

    /// Do it at once, or ask first if changes would be lost.
    pub fn go(&mut self, next: Next) {
        if self.has_changes() {
            self.dialog = Some(Dialog::Unsaved(next));
        } else {
            self.go_now(next);
        }
    }

    pub(crate) fn has_changes(&self) -> bool {
        self.document.as_ref().is_some_and(Document::is_changed)
    }

    pub(crate) fn go_now(&mut self, next: Next) {
        match next {
            Next::Open(path) => {
                let result = self.open(&path);
                self.tell(result);
            }
            Next::Show(sheet, name) => {
                let doubt = doubt(&sheet);
                self.show_document(Document::new(sheet), name);
                if let Some(doubt) = doubt {
                    self.message = format!("Imported, but {doubt}.");
                }
            }
            Next::Quit => self.quit = true,
        }
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        let document = Document::open(path)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.show_document(document, name.into_owned());
        Ok(())
    }

    fn show_document(&mut self, mut document: Document, name: String) {
        if let Some(contract) = &self.contract {
            document.locked = contract.metadata_layers(&name);
        }
        let layers = document.sheet().layers.len();
        self.visible = vec![true; layers];
        self.layer = FIRST_DRAWN.min(layers - 1);
        self.editors.clear();
        self.selection = None;
        self.corner = None;
        self.scroll = [0; 2];
        self.animation = Animation::default();
        self.message = format!("{name}: {layers} layers");
        self.name = name;
        self.document = Some(document);
    }

    /// Read the file again and keep everything else as far as it still fits.
    pub fn reload(&mut self) -> Result<()> {
        if let Some(document) = &mut self.document {
            document.reload()?;
            self.fit();
            self.message = "Reloaded".into();
        }
        Ok(())
    }

    /// The sheet may have other layers and frames than before.
    fn fit(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let layers = document.sheet().layers.len();
        self.visible.resize(layers, true);
        if self.layer >= layers {
            self.layer = 1;
        }
        let grid = Grid::of(document.sheet()).ok();
        self.editors.retain(|editor| {
            editor.layer < layers
                && grid
                    .as_ref()
                    .is_some_and(|grid| editor.angle < grid.angles && editor.column < grid.columns)
        });
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        if let Some(document) = &mut self.document {
            document.save(path)?;
            self.message = format!("Saved to {}", path.display());
        }
        Ok(())
    }

    pub fn undo(&mut self) {
        if self.document.as_mut().is_some_and(Document::undo) {
            self.fit();
        }
    }

    pub fn redo(&mut self) {
        if self.document.as_mut().is_some_and(Document::redo) {
            self.fit();
        }
    }

    pub fn rotate_selection(&mut self, clockwise: bool) {
        let (Some(document), Some(area)) = (&mut self.document, self.selection) else {
            return;
        };
        document.begin();
        let turned = document.edit_layer(self.layer, |layer| rotate(layer, area, clockwise));
        self.selection = self.tell(turned).or(Some(area));
    }

    pub fn fill_selection(&mut self, with: Parts) -> Result<()> {
        if let (Some(document), Some(area)) = (&mut self.document, self.selection) {
            document.begin();
            let count = document.edit_layer(self.layer, |layer| fill(layer, area, with))?;
            self.message = format!("Filled {count} cells.");
        }
        Ok(())
    }

    pub fn replace_in_selection(&mut self, find: Parts, with: Parts) -> Result<()> {
        if let (Some(document), Some(area)) = (&mut self.document, self.selection) {
            document.begin();
            let count =
                document.edit_layer(self.layer, |layer| replace(layer, area, find, with))?;
            self.message = format!("Replaced {count} cells.");
        }
        Ok(())
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.corner = None;
    }

    pub fn toggle_selecting(&mut self) {
        self.is_selecting = !self.is_selecting;
        if !self.is_selecting {
            self.clear_selection();
        }
    }

    pub fn start_animation(&mut self, animation: i64) {
        self.animation.is_running = true;
        self.animation.place.animation = animation;
        self.animation.place.frame = 0;
        self.animation.next = 0.0;
    }

    pub fn stop_animation(&mut self) {
        self.animation.is_running = false;
    }

    /// When something changes without input.
    pub fn next_change(&self) -> Option<f64> {
        let now = self.ui.input.time;
        if self.dialog.as_ref().is_some_and(Dialog::is_busy) {
            return Some(now + 0.02);
        }
        self.animation.is_running.then_some(self.animation.next)
    }

    /// Draw a frame of the window and do what is asked for in it.
    pub fn frame(&mut self, input: Input) {
        let mut ui = std::mem::take(&mut self.ui);
        self.pictures = Pictures::default();
        ui.begin(input, false);
        ui.modal = self.dialog.as_ref().map(Dialog::name);
        let [columns, rows] = ui.input.size;
        ui.panel("toolbar", Rect::new(0, 0, columns, TOOLBAR), |ui| {
            self.toolbar(ui)
        });
        let height = (rows - TOOLBAR - STATUS).max(1);
        let place = Rect::new(0, TOOLBAR, SIDEBAR, height);
        ui.panel("sidebar", place, |ui| self.sidebar(ui));
        let place = Rect::new(SIDEBAR, TOOLBAR, (columns - SIDEBAR).max(1), height);
        ui.panel("sheet", place, |ui| self.sheet_view(ui));
        let place = Rect::new(0, rows - STATUS, columns, STATUS);
        ui.panel("status", place, |ui| self.status(ui));
        self.cell_editors(&mut ui);
        self.dialogs(&mut ui);
        if !ui.has_keyboard() {
            self.read_keys(&ui);
        }
        ui.end();
        self.ui = ui;
    }

    /// The pixels of the last frame.
    pub fn pixels(&self) -> Picture {
        self.pictures.compose(&self.ui.canvas)
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let has_sheet = self.document.is_some();
        if ui.button("Open") {
            self.dialog = Some(self.open_dialog());
        }
        ui.same_line();
        if ui.button("Browse XP Files...") {
            self.dialog = Some(self.browser());
        }
        ui.same_line();
        if ui.button("Import PNG...") {
            self.dialog = Some(self.import_file_dialog());
        }
        ui.same_line();
        ui.disabled_if(!has_sheet, |ui| {
            if ui.button("Save") {
                self.save_again();
            }
            ui.same_line();
            if ui.button("Save As") {
                self.dialog = Some(self.save_dialog());
            }
        });
        ui.same_line();
        if ui.button("Info") {
            self.dialog = Some(Dialog::Info);
        }
        ui.same_line();
        if ui.button("Exit") {
            self.go(Next::Quit);
        }

        if ui.button("Undo") {
            self.undo();
        }
        ui.same_line();
        if ui.button("Redo") {
            self.redo();
        }
        ui.same_line();
        if ui.pick("Select", self.is_selecting).clicked {
            self.toggle_selecting();
        }
        ui.same_line();
        ui.disabled_if(self.selection.is_none(), |ui| {
            if ui.button("CW") {
                self.rotate_selection(true);
            }
            ui.same_line();
            if ui.button("CCW") {
                self.rotate_selection(false);
            }
            ui.same_line();
            if ui.button("Fill Selection...") {
                self.dialog = Some(Dialog::fill());
            }
            ui.same_line();
            if ui.button("Find & Replace...") {
                self.dialog = Some(Dialog::replace());
            }
        });
        ui.same_line();
        ui.int_slider("Zoom", &mut self.zoom, ZOOM);
    }

    /// Save where the sheet came from, or ask where.
    pub fn save_again(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        match document.path.clone() {
            Some(path) => {
                let result = self.save(&path);
                self.tell(result);
            }
            None => self.dialog = Some(self.save_dialog()),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let Some(document) = &mut self.document else {
            return;
        };
        let layers = 1..document.sheet().layers.len();
        ui.colored(NOTICE, "Active Layer");
        for i in layers.clone() {
            let is_locked = document.locked.contains(&i);
            let label = match i {
                _ if is_locked => format!("Layer {i} (locked)"),
                1 => format!("Layer {i} (heights)"),
                _ => format!("Layer {i}"),
            };
            if ui.pick(&label, i == self.layer).clicked {
                self.layer = i;
            }
        }
        if let Some(contract) = &self.contract {
            let metadata = contract.metadata_layers(&self.name);
            let mut is_unlocked = document.locked.is_empty();
            if !metadata.is_empty() && ui.checkbox("Unlock metadata", &mut is_unlocked).changed {
                document.locked = if is_unlocked { Vec::new() } else { metadata };
            }
        }
        ui.label("");
        ui.colored(NOTICE, "Visible Layers");
        ui.scoped("visible", |ui| {
            for i in layers {
                ui.checkbox(&format!("Layer {i}"), &mut self.visible[i]);
            }
        });
        ui.label("");
        ui.colored(NOTICE, "Preview");
        let picture = self.animation_picture(ui.input.time);
        self.pictures.show(ui, picture);
        for (i, label) in [(0, "Idle"), (1, "Walk")] {
            if ui.button(label) {
                self.start_animation(i);
            }
            ui.same_line();
        }
        if ui.button("Stop") {
            self.stop_animation();
        }
    }

    fn animation_picture(&mut self, time: f64) -> Picture {
        let is_due = self.animation.is_running && time >= self.animation.next;
        if is_due && let Some(picture) = self.next_animation_picture() {
            self.animation.picture = Some(picture);
            self.animation.next = time + FRAME_TIME;
        }
        let empty = || Picture::new([PREVIEW; 2], [0; 3]);
        self.animation.picture.clone().unwrap_or_else(empty)
    }

    fn next_animation_picture(&mut self) -> Option<Picture> {
        let document = self.document.as_ref()?;
        let place = &mut self.animation.place;
        let frame = Grid::of(document.sheet()).ok()?.find(*place);
        place.frame += 1;
        if place.frame >= frame.anim_length as i64 {
            place.frame = 0;
            place.angle += 1;
        }
        let [x, y, w, h] = frame.pixel_rect;
        let size = [(w * PREVIEW_HEIGHT / h).max(1), PREVIEW_HEIGHT];
        let mut all = Picture::new([PREVIEW; 2], [0; 3]);
        all.center(&View::new(document.sheet(), &self.visible).part([x, y], [w, h], size));
        Some(all)
    }

    fn sheet_view(&mut self, ui: &mut Ui) {
        let Some(document) = &self.document else {
            return;
        };
        let sheet = View::new(document.sheet(), &self.visible);
        let sheet_size = sheet.size().map(|size| size as i32);
        let glyph = GLYPH as i32;
        // The scroll bars are beside a gap of a cell and below.
        let view = [ui.room() - 2, ui.rows_left() - 1].map(|size| size.max(1) * glyph);
        let full = sheet_size.map(|size| size * self.zoom);
        let farthest = [0, 1].map(|i| (full[i] - view[i]).max(0));
        for i in 0..2 {
            self.scroll[i] = self.scroll[i].clamp(0, farthest[i]);
        }

        let picture = self.sheet_part(sheet, view.map(|size| size as usize));
        let response = self.pictures.show(ui, picture);
        if response.hovered {
            let wheel = std::mem::take(&mut ui.input.wheel);
            let axis = usize::from(!ui.input.shift);
            self.scroll[axis] -= (wheel * 4.0 * GLYPH as f32) as i32;
        }
        ui.same_line();
        scroll_bar(ui, 1, view, full[1], &mut self.scroll[1]);
        scroll_bar(ui, 0, view, full[0], &mut self.scroll[0]);

        let size = glyph * self.zoom;
        let at = self.pictures.mouse(ui, &response);
        let at = at.map(|at| [0, 1].map(|i| (at[i] + self.scroll[i]).div_euclid(size)));
        let bounds = sheet_size.map(|size| size / glyph);
        let Some(at) = at.filter(|&at| Rect::new(0, 0, bounds[0], bounds[1]).contains(at)) else {
            return;
        };
        if self.is_selecting {
            if response.pressed {
                self.corner = Some(at);
            }
            if let (true, Some(corner)) = (response.held, self.corner) {
                self.selection = Some(spanning(corner, at));
            }
        } else if response.double_clicked {
            self.open_cells(at, ui.input.size);
        }
    }

    /// What is seen of the zoomed sheet, with the lines between the frames and the selection.
    fn sheet_part(&self, sheet: View, size: [usize; 2]) -> Picture {
        let zoom = self.zoom as usize;
        let scroll = self.scroll.map(|v| v as usize);
        let full = sheet.size().map(|size| size * zoom);
        let grid = Grid::of(sheet.sheet).ok();
        let frame = grid.map_or(full, |grid| grid.frame.map(|v| v * GLYPH * zoom));
        let mut picture = Picture::new(size, EMPTY);
        for y in 0..size[1].min(full[1]) {
            for x in 0..size[0].min(full[0]) {
                let [x_all, y_all] = [x + scroll[0], y + scroll[1]];
                let is_line = x_all.is_multiple_of(frame[0]) && y_all % 8 < 4
                    || y_all.is_multiple_of(frame[1]) && x_all % 8 < 4;
                let color = if is_line {
                    Some(GRID)
                } else {
                    sheet.get(x_all / zoom, y_all / zoom)
                };
                picture.set(x, y, color.unwrap_or(EMPTY));
            }
        }
        if let Some(Rect { x, y, w, h }) = self.selection {
            let cell = GLYPH as i32 * self.zoom;
            let [x, y] = [x * cell - self.scroll[0], y * cell - self.scroll[1]];
            picture.frame(Rect::new(x, y, w * cell, h * cell), [255; 3], [6, 3]);
        }
        picture
    }

    /// Edit the frame with this cell.
    pub fn open_cells(&mut self, [x, y]: [i32; 2], window: [i32; 2]) {
        let Some(document) = &self.document else {
            return;
        };
        let Some(grid) = self.tell(Grid::of(document.sheet())) else {
            return;
        };
        let [column, angle] = [x as usize / grid.frame[0], y as usize / grid.frame[1]];
        if column >= grid.columns || angle >= grid.angles {
            return;
        }
        self.opened += 1;
        let step = self.editors.len() as i32 * 2;
        let [columns, rows] = window;
        let place = Rect::new(
            (SIDEBAR + step).min(columns - 20).max(0),
            (TOOLBAR + step).min(rows - 10).max(0),
            (columns - SIDEBAR).clamp(20, 80),
            (rows - TOOLBAR - STATUS).clamp(10, 66),
        );
        let editor = CellEditor::new(self.opened, angle, column, self.layer, place);
        self.editors.push(editor);
    }

    fn cell_editors(&mut self, ui: &mut Ui) {
        let Some(document) = &mut self.document else {
            return;
        };
        let Ok(grid) = Grid::of(document.sheet()) else {
            return;
        };
        let mut wishes = Vec::new();
        let mut errors = Vec::new();
        let pictures = &mut self.pictures;
        let visible = &self.visible;
        self.editors.retain_mut(|editor| {
            let shown = editor.show(ui, pictures, document, visible, &grid, &mut wishes);
            shown.unwrap_or_else(|error| {
                errors.push(error);
                true
            })
        });
        for error in errors {
            self.message = format!("Error: {error}");
        }
        for wish in wishes {
            match wish {
                Wish::Undo => self.undo(),
                Wish::Redo => self.redo(),
            }
        }
        if self.dialog.is_none()
            && let Some(clicked) = self.clicked_editor(ui)
        {
            let editor = self.editors.remove(clicked);
            self.editors.push(editor);
        }
    }

    /// The editor in front at the place where the mouse went down.
    fn clicked_editor(&self, ui: &Ui) -> Option<usize> {
        let mut editors = self.editors.iter().rev();
        let behind = editors.position(|editor| ui.pressed_inside(editor.place()))?;
        Some(self.editors.len() - 1 - behind)
    }

    fn status(&mut self, ui: &mut Ui) {
        ui.colored(
            if self.message.starts_with("Error") {
                NOTICE
            } else {
                DIM
            },
            &self.message,
        );
    }

    fn read_keys(&mut self, ui: &Ui) {
        let input = &ui.input;
        for key in &input.keys {
            match (key, input.ctrl, input.shift) {
                (Key::Escape, ..) => self.clear_selection(),
                (Key::Letter('z'), true, false) => self.undo(),
                (Key::Letter('z'), true, true) => self.redo(),
                (Key::Letter('r'), true, shift) => self.rotate_selection(!shift),
                (Key::Letter('s'), true, false) => self.save_again(),
                (Key::Letter('s'), true, true) if self.document.is_some() => {
                    self.dialog = Some(self.save_dialog());
                }
                (Key::Letter('o'), true, _) => self.dialog = Some(self.open_dialog()),
                _ => {}
            }
        }
        let Some(document) = &mut self.document else {
            return;
        };
        if let (Some(editor), Ok(grid)) = (self.editors.last_mut(), Grid::of(document.sheet())) {
            let result = editor.read_keys(ui, document, &grid);
            self.tell(result);
        }
    }
}

/// A bar beside (axis 1) or below (axis 0) a view, in pixels.
fn scroll_bar(ui: &mut Ui, axis: usize, view: [i32; 2], full: i32, scroll: &mut i32) {
    let length = view[axis] / GLYPH as i32;
    let farthest = (full - view[axis]).max(0);
    let size = (length * view[axis] / full.max(1)).clamp(1, length);
    let first = (length - size) * *scroll / farthest.max(1);
    let cells: Vec<Cell> = (0..length)
        .map(|i| Cell {
            glyph: 32,
            fg: TEXT,
            bg: Some(if (first..first + size).contains(&i) {
                DIM
            } else {
                TITLE
            }),
        })
        .collect();
    let [w, h] = if axis == 0 { [length, 1] } else { [1, length] };
    let response = ui.scoped(("bar", axis), |ui| ui.picture(w, h, &cells));
    if let (true, Some(mouse)) = (response.held, ui.input.mouse) {
        let start = [response.rect.x, response.rect.y][axis];
        let at = (mouse[axis] / GLYPH as f32) as i32 - start - size / 2;
        *scroll = (at * farthest / (length - size).max(1)).clamp(0, farthest);
    }
}
