//! Undoes and redoes every kind of change, among them those that the C++ editor can not undo.

use std::path::Path;

use asciicker_editor::assets::Library;
use asciicker_editor::placing::ITEMS;
use asciicker_editor::session::Editor;
use asciicker_editor::window::NoWindow;
use asciicker_sim::a3d::MinimapMarker;

const COMMANDS: &[&str] = &[
    "STAMP 60 60 30 0.4 2",
    "SET_TERRAIN_HEIGHT 41000",
    "SET_HEIGHT_CELL 9 9 0 0 45000",
    "FLIP_DIAG 9 9 0 0",
    "ADD_PATCH 16 3 50000",
    "ADD_PATCH -1 40 100",
    "DEL_PATCH 0 0",
    "BATCH_SET_CELLS 9 3 10 10 11 10 40 40",
    "BATCH_ELEV_DELTA 300 3 20 20 21 20 60 20",
    "BLUR_TERRAIN 60 20 30 1",
    "PLACE_MESH Cube 40 40 41000 2",
    "PLACE_MESH BigCube 60 50 41000 1.5",
    "MOVE_INSTANCE 1 3 4 5",
    "SCALE_INSTANCE 1 2 2 2",
    "PLACE_SPRITE enemygen.xp 30 40 41000 45",
    "DEBUG_AXIS",
    "BAKE_MESH_TO_TERRAIN",
    "DELETE_INSTANCE 0",
    "DELETE_ALL_MESHES",
    "PLACE_ENEMYGEN 1 2 3",
    "PLACE_ENEMYGEN 4 5 6",
    "DELETE_ENEMYGEN 0",
    "DELETE_ALL_ENEMYGENS",
    "FL4131_APPLY_EXTENDED_PRESET 5 3",
];

/// The map without the order of its instances, which depends on the tree they are in.
fn saved(editor: &Editor) -> Vec<u8> {
    let mut map = editor.document.to_map();
    map.instances
        .sort_by_cached_key(|instance| format!("{instance:?}"));
    map.write().unwrap()
}

#[test]
fn all_changes_can_be_undone() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if !assets.join("meshes/Cube.akm").exists() {
        eprintln!("skipped: run scripts/fetch_assets.sh first");
        return;
    }
    let mut editor = Editor::new(Library::new(&assets));
    let mut states = vec![saved(&editor)];
    let mut names = Vec::new();
    for command in COMMANDS {
        let answer = editor.command(command, &mut NoWindow).unwrap();
        assert!(!answer.contains("Error"), "{answer}");
        states.push(saved(&editor));
        names.push(*command);
    }
    type Change = fn(&mut Editor);
    let changes: [(&str, Change); 9] = [
        ("item", |editor| {
            editor.place(ITEMS[3].instance([20.0, 30.0, 41000.0]));
        }),
        ("mesh", |editor| {
            editor.command("PLACE_MESH Cube 40 40 41000 2", &mut NoWindow);
        }),
        ("raise", |editor| editor.raise(500, None)),
        ("sink", |editor| editor.raise(-900, Some(41000))),
        ("move", |editor| {
            editor
                .selection
                .extend(editor.document.world.listed_order());
            editor.move_selection([1.0, 2.0, 3.0]);
        }),
        ("delete", Editor::delete_selection),
        ("move terrain", |editor| {
            assert!(editor.document.move_terrain(3, -5));
        }),
        ("markers", |editor| {
            editor.document.edit_markers(|markers| {
                markers.push(MinimapMarker {
                    name: "Library".into(),
                    label: String::new(),
                    pos: [5.0, 6.0],
                    fg: 7,
                    glyph: b'L',
                    kind: 1,
                });
            });
        }),
        ("theme", |editor| {
            editor.themes.toggle(&mut editor.document, 2, 0);
        }),
    ];
    for (name, change) in changes {
        change(&mut editor);
        states.push(saved(&editor));
        names.push(name);
    }
    for (state, name) in states.iter().zip(&names).rev() {
        editor.undo(0);
        assert!(saved(&editor) == *state, "undo of {name}");
    }
    assert!(!editor.document.history.can_undo());
    for (state, name) in states[1..].iter().zip(&names) {
        editor.redo(0);
        assert!(saved(&editor) == *state, "redo of {name}");
    }
    assert!(!editor.document.history.can_redo());
}
