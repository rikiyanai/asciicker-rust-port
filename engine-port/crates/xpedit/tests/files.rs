//! Saving must never damage a sheet.

use std::fs;
use std::path::{Path, PathBuf};

use asciicker_viewer::sheet::{Cell, MAGENTA, Sheet};
use asciicker_viewer::{cli::CONTRACT_DATA, contract::Contract, data_file, root};
use asciicker_xpedit::app::App;
use asciicker_xpedit::document::Document;

const CELL: Cell = Cell {
    glyph: 254,
    fg: [1, 2, 3],
    bg: MAGENTA,
};

/// A folder for one test, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("xpedit-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).expect("a folder for the test");
        Self(path)
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).expect("the folder of the test");
        let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
        entries.flatten().map(name).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sheets() -> Vec<PathBuf> {
    let folder = fs::read_dir(root().join("assets/sprites")).expect("the sheets");
    let paths = folder.flatten().map(|entry| entry.path());
    let mut paths: Vec<PathBuf> = paths
        .filter(|path| path.extension().is_some_and(|name| name == "xp"))
        .collect();
    paths.sort();
    assert!(paths.len() >= 213, "{} sheets", paths.len());
    paths
}

fn change(document: &mut Document, layer: usize) {
    document.begin();
    document
        .edit_layer(layer, |layer| layer.set(0, 0, CELL))
        .expect("a layer to edit");
}

#[test]
fn every_sheet_survives_opening_and_saving() {
    let folder = Folder::new("all");
    let copy = folder.0.join("copy.xp");
    for path in sheets() {
        let original = fs::read(&path).expect("a sheet");
        let sheet = Sheet::parse(&original).expect("a sheet");

        let mut document = Document::open(&path).expect("a sheet");
        document.save(&copy).expect("saved");
        assert_eq!(
            fs::read(&copy).expect("a file"),
            original,
            "{}",
            path.display()
        );

        // Written new because something changed, and once more after going back.
        change(&mut document, 2);
        document.save(&copy).expect("saved");
        let changed = Sheet::read(&copy).expect("a sheet");
        assert_eq!(&changed, document.sheet());
        assert_eq!(changed.layers[2].cell(0, 0), CELL);
        document.undo();
        document.save(&copy).expect("saved");
        assert_eq!(
            Sheet::read(&copy).expect("a sheet"),
            sheet,
            "{}",
            path.display()
        );
    }
    assert_eq!(folder.files(), ["copy.xp"], "nothing else is left over");
}

#[test]
fn a_failed_save_leaves_the_file_alone() {
    let folder = Folder::new("failed");
    let path = folder.0.join("sheet.xp");
    let source = root().join("assets/sprites/player-nude.xp");
    fs::copy(&source, &path).expect("a copy");
    let before = fs::read(&path).expect("a file");

    let mut document = Document::open(&path).expect("a sheet");
    document.begin();
    document
        .edit_layer(2, |layer| layer.set(3, 4, Cell { glyph: 256, ..CELL }))
        .expect("a layer to edit");
    let error = document
        .save(&path)
        .expect_err("a glyph that the game can not load");
    assert!(
        error
            .to_string()
            .contains("layer 2 has a glyph above 255 at (3,4)"),
        "{error}"
    );
    assert_eq!(fs::read(&path).expect("a file"), before);
    assert!(document.is_changed());

    // A folder is in the way of the new file.
    document.undo();
    change(&mut document, 2);
    let taken = folder.0.join("taken.xp");
    fs::create_dir(&taken).expect("a folder");
    document.save(&taken).expect_err("a folder is not a file");
    assert!(document.is_changed());
    let mut files = folder.files();
    files.sort();
    assert_eq!(files, ["sheet.xp", "taken.xp"], "nothing else is left over");
    assert!(
        document
            .path
            .as_deref()
            .is_some_and(|path| path.ends_with("sheet.xp"))
    );
}

#[test]
fn a_sheet_without_enough_layers_is_not_saved() {
    let folder = Folder::new("layers");
    let sheet = Sheet::read(&root().join("assets/sprites/player-nude.xp")).expect("a sheet");
    let mut document = Document::new(Sheet::new(sheet.layers[..2].to_vec()));
    let path = folder.0.join("two.xp");
    document.save(&path).expect_err("too few layers");
    assert!(!path.exists());
}

#[test]
fn metadata_of_a_contract_is_locked() {
    let contract = Contract::read(&data_file(CONTRACT_DATA)).expect("the contract");
    let mut count = 0;
    for path in sheets() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let locked = contract.metadata_layers(&name);
        if locked.is_empty() {
            continue;
        }
        count += 1;
        assert!(
            locked.contains(&0) && locked.contains(&1),
            "{name}: {locked:?}"
        );
        let mut app = App::new();
        app.open(&path).expect("a sheet");
        let document = app.document.as_mut().expect("a sheet");
        let before = document.sheet().clone();
        for layer in [0, 1] {
            document.begin();
            let result = document.edit_layer(layer, |layer| layer.set(0, 0, CELL));
            assert!(result.is_err(), "{name} layer {layer}");
        }
        assert_eq!(document.sheet(), &before);
        assert!(!document.is_changed());
    }
    assert_eq!(count, 123);
}

#[test]
fn reloading_can_be_undone() {
    let folder = Folder::new("reload");
    let path = folder.0.join("sheet.xp");
    fs::copy(root().join("assets/sprites/player-nude.xp"), &path).expect("a copy");
    let mut app = App::new();
    app.open(Path::new(&path)).expect("a sheet");
    let document = app.document.as_mut().expect("a sheet");
    let on_disk = document.sheet().clone();
    change(document, 2);
    let changed = document.sheet().clone();
    app.reload().expect("reloaded");
    assert_eq!(app.document.as_ref().expect("a sheet").sheet(), &on_disk);
    app.undo();
    let document = app.document.as_ref().expect("a sheet");
    assert_eq!(document.sheet(), &changed);
    assert!(document.is_changed());
}
