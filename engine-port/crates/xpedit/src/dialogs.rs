//! Questions that must be answered before the work goes on.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use asciicker_editor::canvas::Rect;
use asciicker_editor::widgets::{DIM, NOTICE, TEXT, Ui, WARNING};
use asciicker_viewer::sheet::{Rgb, Sheet};
use asciicker_viewer::{Error, Result, root};
use image::DynamicImage;

use crate::app::{App, Next};
use crate::cells::pick_color;
use crate::edit::Parts;
use crate::import::{Method, import};
use crate::picture::{GLYPH, Picture, draw_thumbnail};

const FOLDER: Rgb = [255, 255, 0];
const SELECTED: Rgb = [0x44, 0x88, 0xff];
const UNSELECTED: Rgb = [0x30; 3];

const INFO: &str = "\
1. NAVIGATION:
   - Double click a frame of the sheet to edit its cells.
   - In the cell window, use the buttons to navigate:
     < > : Frames (horizontal)
     ^ v : Angles (vertical)

2. EDITING:
   - Shortcuts: Ctrl+Z (Undo), Ctrl+Shift+Z (Redo),
     Ctrl+R / Ctrl+Shift+R (rotate the selection), Escape (no selection),
     Ctrl+S (Save), Ctrl+Shift+S (Save As), Ctrl+O (Open)
   - In the cell window: P, D, S, E choose a tool.
   - Copy/Paste (Ctrl+C / Ctrl+V): select an area first.
   - Select, then drag over the sheet: rotate, fill or replace there.

3. LAYERS:
   - 'Active Layer': the layer you are editing.
   - 'Visible Layers': what is shown.
   - Layer 0 (color keys) is never changed. Layer 1 holds the heights; it is
     only shown in the cell window.";

#[derive(Debug)]
pub enum Dialog {
    File(FileDialog),
    Browser(Browser),
    Import(ImportDialog),
    Fill(PartsForm),
    Replace { find: PartsForm, with: PartsForm },
    Info,
    Unsaved(Next),
}

impl Dialog {
    pub fn name(&self) -> &'static str {
        match self {
            Self::File(dialog) => dialog.purpose.title(),
            Self::Browser(_) => "XP File Browser",
            Self::Import(_) => "Import PNG",
            Self::Fill(_) => "Fill Selection",
            Self::Replace { .. } => "Find & Replace",
            Self::Info => "Instructions",
            Self::Unsaved(_) => "Unsaved changes",
        }
    }

    /// Whether something goes on without input.
    pub fn is_busy(&self) -> bool {
        match self {
            Self::Browser(browser) => browser.is_loading(),
            Self::Import(import) => import.is_busy(),
            _ => false,
        }
    }

    pub fn fill() -> Self {
        Self::Fill(PartsForm::default())
    }

    pub fn replace() -> Self {
        Self::Replace {
            find: PartsForm::default(),
            with: PartsForm::default(),
        }
    }
}

/// A glyph and two colors, each of which may count or not.
#[derive(Debug, Clone)]
pub struct PartsForm {
    pub glyph: String,
    pub fg: Rgb,
    pub bg: Rgb,
    /// Glyph, foreground and background.
    pub is_used: [bool; 3],
}

impl Default for PartsForm {
    fn default() -> Self {
        Self {
            glyph: "0".into(),
            fg: [255; 3],
            bg: [0; 3],
            is_used: [false, true, true],
        }
    }
}

impl PartsForm {
    pub fn parts(&self, is_used: [bool; 3]) -> Result<Parts> {
        let glyph = match is_used[0] {
            true => {
                let glyph = self.glyph.trim().parse::<u8>();
                Some(
                    glyph
                        .map_err(|_| Error("Glyph must be 0-255.".into()))?
                        .into(),
                )
            }
            false => None,
        };
        let parts = Parts {
            glyph,
            fg: is_used[1].then_some(self.fg),
            bg: is_used[2].then_some(self.bg),
        };
        if parts.is_empty() {
            return Err(Error("Check at least one of glyph, FG and BG.".into()));
        }
        Ok(parts)
    }

    /// Without `has_checks`, only what is asked for elsewhere is shown.
    fn show(&mut self, ui: &mut Ui, title: &str, has_checks: bool) {
        ui.scoped(title, |ui| {
            ui.colored(NOTICE, title);
            if has_checks {
                ui.checkbox("Glyph (0-255):", &mut self.is_used[0]);
            } else {
                ui.label("Glyph (0-255):");
            }
            ui.same_line();
            ui.text_field("glyph", &mut self.glyph, 6);
            let colors = [("FG", &mut self.fg), ("BG", &mut self.bg)];
            for ((label, color), is_used) in colors.into_iter().zip(&mut self.is_used[1..]) {
                if has_checks {
                    ui.checkbox(&format!("Use {label}"), is_used);
                }
                pick_color(ui, label, color);
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Open,
    Save,
    Import,
}

impl Purpose {
    fn title(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Save => "Save As",
            Self::Import => "Import PNG: choose a file",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Open | Self::Save => "xp",
            Self::Import => "png",
        }
    }
}

#[derive(Debug)]
pub struct FileDialog {
    purpose: Purpose,
    folder: PathBuf,
    path: String,
    entries: Vec<Entry>,
    show_all: bool,
    /// The file that would be written over was named once.
    asked: bool,
    error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    is_folder: bool,
}

/// Folders first, then the files with an extension, or all.
fn list_folder(folder: &Path, extension: Option<&str>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_folder = path.is_dir();
            let has = path.extension().unwrap_or_default();
            let fits = extension.is_none_or(|wanted| has.eq_ignore_ascii_case(wanted));
            let name = entry.file_name().into_string().ok()?;
            (is_folder || fits).then_some(Entry { name, is_folder })
        })
        .collect();
    entries.sort_by_key(|entry| (!entry.is_folder, entry.name.to_lowercase()));
    if folder.parent().is_some() {
        let name = "..".into();
        let is_folder = true;
        entries.insert(0, Entry { name, is_folder });
    }
    entries
}

/// The folder `name` in `folder`; `..` is the one above.
fn enter(folder: &Path, name: &str) -> PathBuf {
    match name {
        ".." => folder.parent().unwrap_or(folder).into(),
        name => folder.join(name),
    }
}

impl FileDialog {
    fn new(purpose: Purpose, folder: PathBuf) -> Self {
        let mut dialog = Self {
            purpose,
            folder: PathBuf::new(),
            path: String::new(),
            entries: Vec::new(),
            show_all: false,
            asked: false,
            error: String::new(),
        };
        dialog.enter(folder);
        dialog
    }

    fn enter(&mut self, folder: PathBuf) {
        // Some folders have no absolute path or can not be read; they are shown as empty.
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        let extension = (!self.show_all).then(|| self.purpose.extension());
        self.entries = list_folder(&folder, extension);
        self.path = folder.join("").display().to_string();
        self.folder = folder;
        self.asked = false;
    }

    /// Returns the path once it was chosen.
    fn show(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        let before = self.path.clone();
        let mut done = ui.text_field("path", &mut self.path, ui.room());
        self.asked &= self.path == before;
        if self.asked {
            ui.wrapped(NOTICE, "This file exists. Press Overwrite to replace it.");
        }
        if !self.error.is_empty() {
            ui.wrapped(WARNING, &self.error);
        }
        if ui.checkbox("All files", &mut self.show_all).changed {
            self.enter(self.folder.clone());
        }
        let mut folder = None;
        let entries = &self.entries;
        let mut chosen = None;
        ui.scoped(&self.folder, |ui| {
            ui.list("files", (ui.rows_left() - 1).max(3), |ui| {
                ui.rows(entries.len(), |ui, i| {
                    let Entry { name, is_folder } = &entries[i];
                    let color = if *is_folder { FOLDER } else { TEXT };
                    let row = ui.row(name, name, color, false);
                    if row.clicked && *is_folder {
                        folder = Some(name.clone());
                    } else if row.pressed && !is_folder {
                        chosen = Some(name.clone());
                        done |= row.double_clicked;
                    }
                });
            });
        });
        if let Some(name) = chosen {
            let path = self.folder.join(name).display().to_string();
            self.asked &= self.path == path;
            self.path = path;
        }
        let label = match self.purpose {
            Purpose::Open => "Open",
            Purpose::Save if self.asked => "Overwrite",
            Purpose::Save => "Save",
            Purpose::Import => "Import",
        };
        done |= ui.button(label);
        if let Some(name) = folder {
            self.enter(enter(&self.folder, &name));
        }
        done.then(|| self.commit()).flatten()
    }

    fn commit(&mut self) -> Option<PathBuf> {
        let mut path = PathBuf::from(self.path.trim());
        self.error.clear();
        if path.is_dir() {
            self.enter(path);
            return None;
        }
        if path.file_name().is_none() {
            self.error = "Choose a file.".into();
            return None;
        }
        if self.purpose != Purpose::Save {
            return Some(path);
        }
        if path.extension().is_none() {
            path.set_extension("xp");
            self.path = path.display().to_string();
        }
        if path.exists() && !self.asked {
            self.asked = true;
            return None;
        }
        Some(path)
    }
}

/// Small pictures of all sheets in a folder.
#[derive(Debug)]
pub struct Browser {
    folder: PathBuf,
    text: String,
    folders: Vec<String>,
    files: Vec<String>,
    /// Of the first files; the rest follows with the next frames.
    thumbs: Vec<Thumb>,
    selected: Option<usize>,
    error: String,
}

#[derive(Debug)]
struct Thumb {
    plain: Rc<Picture>,
    selected: Rc<Picture>,
    note: String,
}

impl Browser {
    const COLUMNS: usize = 4;
    /// Of a thumbnail with its surroundings, in cells.
    const WIDTH: usize = 18;
    const HEIGHT: usize = 9;
    const THUMB: usize = 100;
    /// Cells of a sheet that are drawn in each direction.
    const CELLS: usize = 40;
    const PER_FRAME: usize = 8;

    fn new(folder: PathBuf) -> Self {
        let mut browser = Self {
            folder: PathBuf::new(),
            text: String::new(),
            folders: Vec::new(),
            files: Vec::new(),
            thumbs: Vec::new(),
            selected: None,
            error: String::new(),
        };
        browser.enter(folder);
        browser
    }

    fn enter(&mut self, folder: PathBuf) {
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        self.text = folder.display().to_string();
        self.error.clear();
        self.thumbs.clear();
        self.selected = None;
        if !folder.is_dir() {
            self.error = "Invalid directory".into();
        }
        let entries = list_folder(&folder, Some("xp"));
        let (folders, files): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|entry| entry.is_folder);
        self.folders = folders.into_iter().map(|entry| entry.name).collect();
        self.files = files.into_iter().map(|entry| entry.name).collect();
        self.folder = folder;
    }

    fn is_loading(&self) -> bool {
        self.thumbs.len() < self.files.len()
    }

    fn load_some(&mut self) {
        for name in self.files[self.thumbs.len()..].iter().take(Self::PER_FRAME) {
            self.thumbs.push(Self::thumb(&self.folder.join(name)));
        }
    }

    fn thumb(path: &Path) -> Thumb {
        let size = [Self::WIDTH, Self::HEIGHT].map(|size| size * GLYPH);
        let (picture, note) = match Sheet::read(path) {
            Ok(sheet) => {
                let angles = sheet.atlas().map_or(1, |atlas| atlas.angles);
                let note = format!("{angles}a {}L", sheet.layers.len());
                let picture = draw_thumbnail(&sheet, Self::CELLS).thumbnail(Self::THUMB);
                (picture, note)
            }
            Err(_) => (Picture::default(), "not readable".into()),
        };
        let [plain, selected] = [UNSELECTED, SELECTED].map(|color| {
            let mut around = Picture::new(size, color);
            around.center(&picture);
            Rc::new(around)
        });
        Thumb {
            plain,
            selected,
            note,
        }
    }

    /// Returns the sheet once it was chosen.
    fn show(&mut self, ui: &mut Ui, pictures: &mut crate::app::Pictures) -> Option<PathBuf> {
        self.load_some();
        let mut folder = None;
        ui.label("Directory:");
        ui.same_line();
        if ui.text_field("folder", &mut self.text, 50) {
            folder = Some(PathBuf::from(&self.text));
        }
        ui.same_line();
        if ui.button("Refresh") {
            folder = Some(PathBuf::from(&self.text));
        }
        if ui.header("Folders", false) {
            ui.list("folders", 8, |ui| {
                for name in &self.folders {
                    if ui.row(name, name, FOLDER, false).clicked {
                        folder = Some(enter(&self.folder, name));
                    }
                }
            });
        }
        let mut done = false;
        ui.scoped(&self.folder, |ui| {
            ui.list("sheets", (ui.rows_left() - 1).max(3), |ui| {
                for (row, files) in self.files.chunks(Self::COLUMNS).enumerate() {
                    let first = row * Self::COLUMNS;
                    let numbers = first..(first + files.len()).min(self.thumbs.len());
                    for i in numbers.clone() {
                        if i > first {
                            ui.same_line();
                        }
                        let thumb = &self.thumbs[i];
                        let is_selected = self.selected == Some(i);
                        let picture = if is_selected {
                            &thumb.selected
                        } else {
                            &thumb.plain
                        };
                        let response = ui.scoped(i, |ui| pictures.show(ui, picture.clone()));
                        if response.pressed {
                            self.selected = Some(i);
                            done |= response.double_clicked;
                        }
                    }
                    for (color, line) in [(TEXT, 0), (DIM, 1)] {
                        let slots = numbers.clone().map(|i| {
                            let text = [&self.files[i], &self.thumbs[i].note][line];
                            format!("{:<1$} ", shorten(text), Self::WIDTH)
                        });
                        ui.colored(color, &slots.collect::<String>());
                    }
                }
            });
        });
        ui.disabled_if(self.selected.is_none(), |ui| done |= ui.button("Open"));
        ui.same_line();
        let count = self.files.len();
        let state = if self.is_loading() { "Found" } else { "Loaded" };
        ui.colored(DIM, &format!("{state} {count} .xp files"));
        if !self.error.is_empty() {
            ui.same_line();
            ui.colored(WARNING, &self.error);
        }
        if let Some(folder) = folder {
            self.enter(folder);
        }
        let selected = self.selected.filter(|_| done)?;
        Some(self.folder.join(&self.files[selected]))
    }
}

/// At most 18 letters, like the slots of the browser.
fn shorten(name: &str) -> String {
    if name.chars().count() > Browser::WIDTH {
        name.chars()
            .take(Browser::WIDTH - 3)
            .chain("...".chars())
            .collect()
    } else {
        name.into()
    }
}

#[derive(Debug)]
pub struct ImportDialog {
    path: PathBuf,
    source: Option<(DynamicImage, Rc<Picture>)>,
    /// Position in [`Self::METHODS`].
    method: usize,
    name: String,
    error: String,
    result: Option<Receiver<Result<Sheet>>>,
}

impl ImportDialog {
    const METHODS: [(Method, &str); 7] = [
        (
            Method::Sprite,
            "Sprite: no background, with reflection, cells of 2x2 px",
        ),
        (
            Method::HalfBlocks(1),
            "Half blocks, 1x (12px cells) - high detail",
        ),
        (Method::HalfBlocks(2), "Half blocks, 2x (24px cells)"),
        (Method::HalfBlocks(3), "Half blocks, 3x (36px cells)"),
        (Method::HalfBlocks(4), "Half blocks, 4x (48px cells)"),
        (Method::HalfBlocks(6), "Half blocks, 6x (72px cells)"),
        (
            Method::HalfBlocks(8),
            "Half blocks, 8x (96px cells) - low detail",
        ),
    ];

    pub fn new(path: &Path) -> Self {
        let image = image::open(path);
        let error = image
            .as_ref()
            .err()
            .map(|error| format!("Error loading: {error}"));
        let source = image.ok().map(|image| {
            let colors = image.to_rgb8();
            let picture = Picture {
                size: [image.width() as usize, image.height() as usize],
                pixels: colors.pixels().map(|pixel| pixel.0).collect(),
            };
            (image, Rc::new(picture.thumbnail(150)))
        });
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Self {
            path: path.into(),
            source,
            method: 0,
            name: name.into_owned(),
            error: error.unwrap_or_default(),
            result: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.result.is_some()
    }

    /// Returns the sheet and its name when it is ready.
    fn show(
        &mut self,
        ui: &mut Ui,
        pictures: &mut crate::app::Pictures,
    ) -> Option<(Sheet, String)> {
        let file = self.path.file_name().unwrap_or_default().to_string_lossy();
        ui.label(&format!("Source: {file}"));
        if let Some((image, thumb)) = &self.source {
            let (w, h) = (image.width(), image.height());
            ui.label(&format!("Dimensions: {w} x {h} px"));
            pictures.show(ui, thumb.clone());
        }
        ui.colored(NOTICE, "Method:");
        for (i, (_, label)) in Self::METHODS.iter().enumerate() {
            if ui.pick(label, i == self.method).clicked {
                self.method = i;
            }
        }
        ui.label("Name:");
        ui.same_line();
        ui.text_field("name", &mut self.name, 30);
        ui.disabled_if(self.is_busy() || self.source.is_none(), |ui| {
            let label = if self.is_busy() {
                "Importing..."
            } else {
                "Import"
            };
            if ui.button(label) {
                self.start();
            }
        });
        if !self.error.is_empty() {
            ui.wrapped(WARNING, &self.error);
        }
        let result = match self.result.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(Error("the import stopped".into())),
        };
        self.result = None;
        match result {
            Ok(sheet) if self.name.trim().is_empty() => Some((sheet, "imported".into())),
            Ok(sheet) => Some((sheet, self.name.trim().into())),
            Err(error) => {
                self.error = format!("Import failed: {error}");
                None
            }
        }
    }

    fn start(&mut self) {
        if let Some((image, _)) = &self.source {
            let (sender, receiver) = channel();
            let (image, method) = (image.clone(), Self::METHODS[self.method].0);
            // Nobody waits anymore if the dialog was closed.
            thread::spawn(move || sender.send(import(&image, method)));
            self.result = Some(receiver);
            self.error.clear();
        }
    }
}

impl App {
    /// Where the open sheet is, or where the sheets of the game are.
    fn folder(&self) -> PathBuf {
        let document = self.document.as_ref();
        let path = document.and_then(|document| document.path.as_deref());
        let folder = path.and_then(Path::parent).map(Path::to_path_buf);
        let sprites = || Some(root().join("assets/sprites")).filter(|path| path.is_dir());
        folder.or_else(sprites).unwrap_or_else(|| ".".into())
    }

    pub fn open_dialog(&self) -> Dialog {
        Dialog::File(FileDialog::new(Purpose::Open, self.folder()))
    }

    pub fn import_file_dialog(&self) -> Dialog {
        Dialog::File(FileDialog::new(Purpose::Import, self.folder()))
    }

    pub fn save_dialog(&self) -> Dialog {
        let mut dialog = FileDialog::new(Purpose::Save, self.folder());
        let name = dialog.folder.join(format!("{}.xp", self.name));
        dialog.path = name.display().to_string();
        Dialog::File(dialog)
    }

    pub fn browser(&self) -> Dialog {
        Dialog::Browser(Browser::new(self.folder()))
    }

    pub(crate) fn dialogs(&mut self, ui: &mut Ui) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        // The dialog was opened in this frame and gets the input from the next one on.
        ui.modal = Some(dialog.name());
        let [columns, rows] = ui.input.size;
        let [w, h] = match &dialog {
            Dialog::Browser(_) => [80, 70],
            Dialog::File(_) => [74, 44],
            Dialog::Import(_) => [44, 34],
            Dialog::Replace { .. } => [40, 38],
            Dialog::Fill(_) => [40, 20],
            Dialog::Info => [80, 28],
            Dialog::Unsaved(_) => [50, 6],
        };
        let [w, h] = [w.min(columns), h.min(rows)];
        let place = Rect::new((columns - w) / 2, (rows - h) / 2, w, h);
        let mut done = false;
        let open = ui.window(dialog.name(), place, |ui| {
            done = self.dialog_content(ui, &mut dialog);
        });
        let escaped = ui.input.pressed(asciicker_editor::widgets::Key::Escape);
        // The content may have opened the next dialog.
        if open && !done && !escaped && self.dialog.is_none() {
            self.dialog = Some(dialog);
        }
    }

    /// Returns whether the dialog is done.
    fn dialog_content(&mut self, ui: &mut Ui, dialog: &mut Dialog) -> bool {
        match dialog {
            Dialog::File(files) => {
                let Some(path) = files.show(ui) else {
                    return false;
                };
                match files.purpose {
                    Purpose::Open => self.go(Next::Open(path)),
                    Purpose::Import => {
                        self.dialog = Some(Dialog::Import(ImportDialog::new(&path)));
                    }
                    Purpose::Save => {
                        if let Err(error) = self.save(&path) {
                            files.error = format!("Error: {error}");
                            return false;
                        }
                    }
                }
                true
            }
            Dialog::Browser(browser) => {
                let chosen = browser.show(ui, &mut self.pictures);
                chosen.is_some_and(|path| {
                    self.go(Next::Open(path));
                    true
                })
            }
            Dialog::Import(import) => {
                let ready = import.show(ui, &mut self.pictures);
                ready.is_some_and(|(sheet, name)| {
                    self.go(Next::Show(sheet, name));
                    true
                })
            }
            Dialog::Fill(form) => {
                form.show(ui, "Fill Selection", true);
                if !ui.button("Fill") {
                    return false;
                }
                let result = form.parts(form.is_used);
                let result = result.and_then(|parts| self.fill_selection(parts));
                self.tell(result).is_some()
            }
            Dialog::Replace { find, with } => {
                find.show(ui, "Find", true);
                with.show(ui, "Replace With", false);
                if !ui.button("Replace") {
                    return false;
                }
                let parts = find.parts(find.is_used);
                let parts = parts.and_then(|parts| Ok((parts, with.parts(find.is_used)?)));
                let result = parts.and_then(|(find, with)| self.replace_in_selection(find, with));
                self.tell(result).is_some()
            }
            Dialog::Info => {
                ui.label(INFO);
                ui.button("OK")
            }
            Dialog::Unsaved(next) => {
                ui.label(&format!("{} has unsaved changes.", self.name));
                if ui.button("Save") {
                    self.save_again();
                    if self.dialog.is_none() && !self.has_changes() {
                        self.go_now(next.clone());
                    }
                    return true;
                }
                ui.same_line();
                if ui.button("Discard") {
                    self.go_now(next.clone());
                    return true;
                }
                ui.same_line();
                ui.button("Cancel")
            }
        }
    }
}
