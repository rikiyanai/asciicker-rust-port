//! Choosing the file of a map to save, load or merge.

use std::path::{Path, PathBuf};

use crate::canvas::Rect;
use crate::merge::offset;
use crate::remote::write_out;
use crate::widgets::{NOTICE, TEXT, Ui, WARNING};
use crate::workbench::{Workbench, sidebar_width};

const FOLDER: [u8; 3] = [255, 255, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Save,
    Load,
    Merge,
}

#[derive(Debug)]
pub struct FileDialog {
    purpose: Purpose,
    path: String,
    folder: PathBuf,
    /// Names, and whether they are folders.
    files: Vec<(String, bool)>,
    /// The file that would be written over has been named once.
    asked: bool,
    error: String,
}

impl FileDialog {
    fn new(purpose: Purpose, map: Option<&Path>) -> Self {
        let mut dialog = Self {
            purpose,
            path: String::new(),
            folder: PathBuf::new(),
            files: Vec::new(),
            asked: false,
            error: String::new(),
        };
        let folder = map.and_then(Path::parent);
        let folder = folder.filter(|folder| !folder.as_os_str().is_empty());
        dialog.open_folder(folder.unwrap_or(Path::new(".")));
        if let Some(map) = map.filter(|_| purpose == Purpose::Save) {
            dialog.path = map.display().to_string();
        }
        dialog
    }

    fn open_folder(&mut self, folder: &Path) {
        // Some folders have no absolute path or can not be read; they are shown as empty.
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.into());
        let mut files: Vec<(String, bool)> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let is_folder = entry.path().is_dir();
                Some((entry.file_name().into_string().ok()?, is_folder))
            })
            .collect();
        files.sort_by_key(|(name, is_folder)| (!is_folder, name.to_lowercase()));
        files.insert(0, ("..".into(), true));
        self.files = files;
        self.path = folder.join("").display().to_string();
        self.folder = folder;
        self.asked = false;
    }
}

impl Workbench {
    pub(crate) fn open_dialog(&mut self, purpose: Purpose) {
        self.dialog = Some(FileDialog::new(purpose, self.editor.path.as_deref()));
    }

    pub(crate) fn close_dialog(&mut self) {
        self.dialog = None;
        self.editor.merging = None;
    }

    pub(crate) fn file_dialog(&mut self, ui: &mut Ui) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let [columns, rows] = ui.input.size;
        let left = sidebar_width(&ui.input) + 1;
        let place = Rect::new(
            left,
            1,
            (columns - left - 1).clamp(24, 70),
            (rows - 2).min(40),
        );
        let (title, commit) = match dialog.purpose {
            Purpose::Save if dialog.asked => ("Save as", "OVERWRITE"),
            Purpose::Save => ("Save as", "SAVE"),
            Purpose::Load => ("Load", "LOAD"),
            Purpose::Merge => ("Merge", "MERGE"),
        };
        let mut done = false;
        let mut cancelled = false;
        let mut folder = None;
        let open = ui.window(title, place, |ui| {
            let before = dialog.path.clone();
            done |= ui.text_field("path", &mut dialog.path, ui.room());
            dialog.asked &= dialog.path == before;
            if dialog.asked {
                let text = "Overwrite existing file? Press OVERWRITE to confirm.";
                ui.wrapped(NOTICE, text);
            }
            if !dialog.error.is_empty() {
                ui.wrapped(WARNING, &dialog.error);
            }
            let rows = (ui.rows_left() - 2).max(3);
            let mut chosen = None;
            ui.scoped(&dialog.folder, |ui| {
                ui.list("files", rows, |ui| {
                    for (name, is_folder) in &dialog.files {
                        let color = if *is_folder { FOLDER } else { TEXT };
                        let row = ui.row(name, name, color, false);
                        if row.clicked && *is_folder {
                            folder = Some(dialog.folder.join(name));
                        } else if row.pressed && !is_folder {
                            chosen = Some(dialog.folder.join(name));
                            done |= row.double_clicked;
                        }
                    }
                });
            });
            if let Some(path) = chosen {
                dialog.asked &= path.display().to_string() == dialog.path;
                dialog.path = path.display().to_string();
                dialog.error.clear();
                if dialog.purpose == Purpose::Merge && !done {
                    self.editor.merging = None;
                    if let Err(error) = self.editor.open_other(&path) {
                        dialog.error = format!("Load failed: {error}");
                    }
                }
            }
            done |= ui.button(commit);
            ui.same_line();
            if dialog.asked {
                dialog.asked = !ui.button("CLEAR CONFIRM");
            } else {
                cancelled = ui.button("CANCEL");
            }
        });
        if let Some(folder) = folder {
            // Without the "..", so that the path stays short.
            let folder = match folder.ends_with("..") {
                true => dialog.folder.parent().unwrap_or(&dialog.folder).into(),
                false => folder,
            };
            self.editor.merging = None;
            dialog.open_folder(&folder);
        }
        let finished = done && self.commit(&mut dialog);
        if finished || cancelled || !open {
            self.close_dialog();
        } else {
            self.dialog = Some(dialog);
        }
    }

    /// Returns whether the dialog is done.
    fn commit(&mut self, dialog: &mut FileDialog) -> bool {
        let path = PathBuf::from(&dialog.path);
        let editor = &mut self.editor;
        dialog.error.clear();
        let result = match dialog.purpose {
            Purpose::Save if path.is_dir() || dialog.path.is_empty() => {
                dialog.error = "Save failed: choose a path first.".into();
                return false;
            }
            Purpose::Save if path.exists() && !dialog.asked => {
                dialog.asked = true;
                return false;
            }
            Purpose::Save => editor.save(&path),
            Purpose::Load => editor.load(&path),
            Purpose::Merge => {
                let opened = match editor.merging {
                    Some(_) => Ok(()),
                    None => editor.open_other(&path),
                };
                if let Some(other) = editor.merging.take() {
                    let merged = editor.document.merge(&other, offset(&editor.view));
                    write_out(&format!(
                        "[EDITOR] Merged {} patches and {} instances\n",
                        merged.patches, merged.instances
                    ));
                }
                opened
            }
        };
        if let Err(error) = result {
            let what = match dialog.purpose {
                Purpose::Save => "Save",
                _ => "Load",
            };
            dialog.error = format!("{what} failed: {error}");
            return false;
        }
        true
    }
}
