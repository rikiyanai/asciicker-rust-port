//! Sheets outside the reviewed corpus: the ones made for this project, and ones without contract.

use std::path::{Path, PathBuf};

use asciicker_viewer::cli::CONTRACT_DATA;
use asciicker_viewer::contract::Contract;
use asciicker_viewer::contract_view::{Options, Viewer};
use asciicker_viewer::terminal::Key;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

fn root() -> PathBuf {
    Path::new(CRATE).join("../..")
}

fn contract() -> Contract {
    Contract::read(&Path::new(CRATE).join("data").join(CONTRACT_DATA)).unwrap()
}

fn open(sheet: &str, sprites: &Path) -> Viewer {
    let options = Options {
        sheet: sheet.to_owned(),
        ..Options::default()
    };
    Viewer::new(contract(), &root(), sprites, options).unwrap()
}

fn press(viewer: &mut Viewer, keys: &str) -> String {
    for key in keys.chars() {
        assert!(viewer.handle(Key::Char(key)).unwrap());
    }
    viewer.screen(200).unwrap()
}

#[test]
fn every_custom_sheet_shows_its_contract() {
    let custom = contract().custom;
    assert_eq!(custom.sheets.len(), 8);
    for (index, sheet) in custom.sheets.iter().enumerate() {
        let entry = &sheet.contract;
        let mut viewer = open(&entry.source_xp_id, &root().join("assets/sprites"));
        let layer = press(&mut viewer, &"]".repeat(entry.visual_layer_index));
        let role = entry.semantic_contributions.join(";");
        for text in [
            format!("CUSTOM XP {}/8", index + 1),
            "not part of the reviewed corpus of 115 XP".to_owned(),
            format!("CUSTOM SOURCE CONTRACT (authority:true, {})", custom.owner),
            format!("source_sha256: {}", entry.source_sha256),
            format!("source_commit: {}", entry.source_commit),
            format!("semantic_contributions: {role}"),
            format!("  A={role}"),
            "unresolved=0".to_owned(),
        ] {
            assert!(layer.contains(&text), "{}: {text}", entry.source_xp_id);
        }
        assert!(!layer.contains("REVIEWED FULL-CELL"));
    }
}

#[test]
fn custom_sheets_follow_the_reviewed_ones() {
    let mut viewer = open("", &root().join("assets/sprites"));
    assert!(press(&mut viewer, "").contains("  XP 1/115"));
    assert!(press(&mut viewer, "{").contains("CUSTOM XP 8/8"));
    assert!(press(&mut viewer, "{{{{{{{{").contains("  XP 115/115"));
}

/// New files are read when the program runs.
#[test]
fn opens_a_new_sheet_and_refuses_a_changed_one() {
    let sprites = Path::new(env!("CARGO_TARGET_TMPDIR")).join("new sheets");
    std::fs::create_dir_all(&sprites).unwrap();
    let source = root().join("assets/sprites/player-0000.xp");
    std::fs::copy(&source, sprites.join("brand-new.xp")).unwrap();
    std::fs::copy(&source, sprites.join("player-1100.xp")).unwrap();

    let path = sprites.join("brand-new.xp");
    for name in ["brand-new", path.to_str().unwrap()] {
        let screen = press(&mut open(name, &sprites), "");
        assert!(screen.contains(":: brand-new ==  XP WITHOUT CONTRACT"));
        assert!(screen.contains("-- NO CONTRACT --"));
    }
    let error = open("player-1100", &sprites).screen(200).unwrap_err();
    assert!(
        error
            .0
            .starts_with("source XP hash mismatch for player-1100-L0"),
        "{error}"
    );
}
