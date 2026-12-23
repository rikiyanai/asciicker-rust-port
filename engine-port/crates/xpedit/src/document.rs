//! An open sheet: its file, the steps back and forth, and writing it without risk for the file
//! that is there.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use asciicker_viewer::sheet::{Layer, Sheet};
use asciicker_viewer::{Error, Result, resolve};

const MAX_STEPS: usize = 30;
/// Color keys, heights and a picture: the game needs all three.
const MIN_LAYERS: usize = 3;

#[derive(Debug)]
pub struct Document {
    sheet: Sheet,
    /// None before it is saved for the first time.
    pub path: Option<PathBuf>,
    /// The file as it was read or written last, and what is in it.
    file: Vec<u8>,
    saved: Option<Sheet>,
    /// Layers that must stay as they are.
    pub locked: Vec<usize>,
    /// The sheet before the step that is going on, until something changes.
    before: Option<Sheet>,
    undo: Vec<Sheet>,
    redo: Vec<Sheet>,
}

impl Document {
    pub fn open(path: &Path) -> Result<Self> {
        let (file, sheet) = read(path)?;
        Ok(Self {
            path: Some(resolve(path)),
            saved: Some(sheet.clone()),
            file,
            ..Self::new(sheet)
        })
    }

    /// A sheet without a file.
    pub fn new(sheet: Sheet) -> Self {
        Self {
            sheet,
            path: None,
            file: Vec::new(),
            saved: None,
            locked: Vec::new(),
            before: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Read the file again. What was changed since then can be undone.
    pub fn reload(&mut self) -> Result<()> {
        if let Some(path) = &self.path {
            let (file, sheet) = read(path)?;
            self.begin();
            self.saved = Some(sheet.clone());
            self.file = file;
            self.edit(|old| *old = sheet);
        }
        Ok(())
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// Whether there is something that is not in the file.
    pub fn is_changed(&self) -> bool {
        self.saved.as_ref() != Some(&self.sheet)
    }

    /// Start a step that can be undone. It counts as soon as something changes.
    pub fn begin(&mut self) {
        self.before = Some(self.sheet.clone());
    }

    pub fn edit_layer<T>(&mut self, i: usize, change: impl FnOnce(&mut Layer) -> T) -> Result<T> {
        if i == 0 || i >= self.sheet.layers.len() {
            return Err(Error(format!("layer {i} can not be edited")));
        }
        if self.locked.contains(&i) {
            return Err(Error(format!(
                "layer {i} is metadata in the contract of this sheet; unlock it to edit it"
            )));
        }
        Ok(self.edit(|sheet| change(&mut sheet.layers[i])))
    }

    fn edit<T>(&mut self, change: impl FnOnce(&mut Sheet) -> T) -> T {
        let result = change(&mut self.sheet);
        if let Some(before) = self.before.take_if(|before| *before != self.sheet) {
            self.undo.push(before);
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        result
    }

    /// Returns false if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.before = None;
        let step = self.undo.pop();
        self.go_to(step).is_some_and(|sheet| {
            self.redo.push(sheet);
            true
        })
    }

    pub fn redo(&mut self) -> bool {
        self.before = None;
        let step = self.redo.pop();
        self.go_to(step).is_some_and(|sheet| {
            self.undo.push(sheet);
            true
        })
    }

    fn go_to(&mut self, step: Option<Sheet>) -> Option<Sheet> {
        Some(std::mem::replace(&mut self.sheet, step?))
    }

    /// Write the sheet to `path`, which is its file from now on.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        check(&self.sheet).map_err(|error| about(path, error))?;
        // A sheet that did not change stays the same byte by byte: contracts name its hash.
        let file = if self.is_changed() {
            self.sheet.to_bytes()
        } else {
            self.file.clone()
        };
        if Sheet::parse(&file)? != self.sheet {
            return Err(about(path, "the sheet can not be stored"));
        }
        let path = resolve(path);
        replace_file(&path, &file).map_err(|error| about(&path, error))?;
        self.path = Some(path);
        self.file = file;
        self.saved = Some(self.sheet.clone());
        Ok(())
    }
}

fn read(path: &Path) -> Result<(Vec<u8>, Sheet)> {
    let file = fs::read(path).map_err(|error| about(path, error))?;
    let sheet = Sheet::parse(&file).map_err(|error| about(path, error))?;
    if sheet.layers.len() < 2 {
        return Err(about(path, "a sheet has at least two layers"));
    }
    Ok((file, sheet))
}

fn about(path: &Path, error: impl std::fmt::Display) -> Error {
    Error(format!("{}: {error}", path.display()))
}

/// What the game can not load must not become a file.
pub fn check(sheet: &Sheet) -> Result<()> {
    if sheet.layers.len() < MIN_LAYERS {
        return Err(Error(format!(
            "a sheet needs at least {MIN_LAYERS} layers, this one has {}",
            sheet.layers.len()
        )));
    }
    for (i, layer) in sheet.layers.iter().enumerate() {
        if let Some(at) = layer.cells().iter().position(|cell| cell.glyph > 255) {
            let (x, y) = (at % layer.width, at / layer.width);
            return Err(Error(format!(
                "layer {i} has a glyph above 255 at ({x},{y})"
            )));
        }
    }
    Ok(())
}

/// Write `bytes` beside `path` and put them in its place only when they are on the disk.
pub fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?);
    name.push(format!(".{}.tmp", std::process::id()));
    let new = path.with_file_name(name);
    let write = || {
        let mut file = fs::File::create(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if let Ok(old) = fs::metadata(path) {
            fs::set_permissions(&new, old.permissions())?;
        }
        fs::rename(&new, path)
    };
    write().inspect_err(|_| {
        // It may not even exist.
        let _ = fs::remove_file(&new);
    })
}
