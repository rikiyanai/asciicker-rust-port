//! Plays whole conversations with the wizard.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use asciicker_assetgen::wizard::{Stop, Wizard};

fn picture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/pictures")
        .join(name);
    path.display().to_string()
}

/// Everything the wizard prints for these answers, and its end.
fn talk(staging: &Path, answers: &[&str]) -> (String, Result<(), Stop>) {
    let mut input = Cursor::new(answers.join("\n") + "\n");
    let mut out = Vec::new();
    let result = Wizard {
        input: &mut input,
        out: &mut out,
        color: false,
        staging: staging.into(),
        fit: false,
        browse: None,
        open: |program, path| {
            assert_eq!(program, "xp_sprite_editor");
            assert!(path.is_absolute() && path.is_file());
            Err(std::io::Error::other("not here"))
        },
    }
    .run();
    (String::from_utf8(out).unwrap(), result)
}

fn contains_in_order(text: &str, parts: &[&str]) {
    let mut rest = text;
    for part in parts {
        let Some(at) = rest.find(part) else {
            panic!("{part:?} is missing in the rest of:\n{text}");
        };
        rest = &rest[at + part.len()..];
    }
}

#[test]
fn a_picture_becomes_a_sheet() {
    let staging = tempfile::tempdir().unwrap();
    let file = picture("grid24.png");
    // Wrong answers first, then once back from the summary.
    let answers = [
        "9",
        "x",
        "1",
        "robot",
        "",
        "nothing.png",
        "n",
        &file,
        "0",
        "zwei",
        "2",
        "2,2",
        "",
        "",
        "",
        "2",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "1",
        "y",
    ];
    let (text, result) = talk(staging.path(), &answers);
    result.unwrap();
    contains_in_order(
        &text,
        &[
            "ASCIICKER ASSET GENERATOR",
            "\n  What would you like to do?\n    * [1] Convert a PNG/image to XP sprite\n      [2] ",
            "  Choice [1]:     Choose 1-4.\n",
            "    Enter a number.\n",
            "  Asset name [unnamed]\n  > ",
            "  Input file path:     Error: Source file path is required.\n",
            "    Warning: 'nothing.png' not found.\n  Continue anyway? (y/n) [n]\n  > ",
            "  Number of angles [1]\n  >     Must be between 1 and 35.\n",
            "    Enter a valid integer.\n",
            "  Animation frames (comma-separated) [1]\n  > ",
            "    * [2] 2x (24px cells) — recommended\n",
            "  Enable transparency? [y/N]\n  > ",
            "      [3] None (keep as-is)\n",
            "    Name           robot\n",
            "    Frames         2 + 2\n",
            "    Cell size      24x24 px\n",
            "    Transparency   No\n",
            "    BG mode        key_color\n",
            "      [2] Go back and edit\n",
            "  Asset name [robot]\n  > ",
            "  Animation frames (comma-separated) [2,2]\n  > ",
            "Stage 1/4: Generation...",
            "Stage N0: Input normalization...",
            "Stage 3/4: Processing...",
            "Stage 4/4: Assembly...",
            "  Output: ",
            "robot_auto.xp",
            " KB\n",
            "  Open in XP Tool? [Y/n]\n  >   Could not launch XP Tool: not here\n",
            "  Done!",
        ],
    );
    assert!(staging.path().join("xp/robot_auto.xp").is_file());
}

#[test]
fn a_template_brings_its_layout() {
    let staging = tempfile::tempdir().unwrap();
    let file = picture("walk12.png");
    let answers = [
        "3", "walker", "", "hero", &file, "", "", "", "", "", "", "n",
    ];
    let (text, result) = talk(staging.path(), &answers);
    result.unwrap();
    contains_in_order(
        &text,
        &[
            "  Template name [player_idle_walk]\n  > ",
            "    No template 'walker'. There are: item_potion, item_sword, ",
            "  Number of angles [8]\n",
            "  Animation frames (comma-separated) [1,8]\n",
            "    * [1] 1x (12px cells)\n",
            "    Template       player_idle_walk\n",
            "   Copied input file to ",
            "   Dimensions validated: (108, 96)\n",
            "hero_auto.xp",
            "  Done!",
        ],
    );
    let copy = staging.path().join("inputs/walk12.png");
    assert_eq!(std::fs::read(copy).unwrap(), std::fs::read(file).unwrap());

    // The same template with a picture that is too small.
    let file = picture("one24.png");
    let answers = ["3", "", "hero", &file, "", "", "", "", "", ""];
    let (text, result) = talk(staging.path(), &answers);
    result.unwrap();
    contains_in_order(
        &text,
        &[
            "  Pipeline error: Grid validation failed for template 'player_idle_walk':\n",
            "  Expected: 108x96px (12px/cell, 8 rows × 9 cols)\n",
            "  Actual: 24x24px\n",
        ],
    );
}

#[test]
fn a_scene_needs_its_file() {
    let staging = tempfile::tempdir().unwrap();
    let scene = PathBuf::from("no such.blend").display().to_string();
    let answers = [
        "2", "cube", "", "2", "cube", &scene, "Box", "3", "4", "2,3", "y", "idle", "1", "5",
        "walk", "20", "10", "30", "", "", "",
    ];
    let (text, result) = talk(staging.path(), &answers);
    result.unwrap();
    contains_in_order(
        &text,
        &[
            "  Blender .blend file:     A .blend file is required.\n",
            "ASCIICKER ASSET GENERATOR",
            "  Object name in scene [Cube]\n  > ",
            "    * [2] 24px/cell (2x) — recommended\n",
            "  Define Blender keyframe ranges per animation? [y/N]\n  > ",
            "    Animation 1 (2 frames) — name (optional): ",
            "    Animation 1 (2 frames) — start keyframe [0]\n  > ",
            "    Animation 1 (2 frames) — end keyframe [1]\n  > ",
            "    Animation 2 (3 frames) — end keyframe [20]\n  >     Must be between 20 and 99999.\n",
            "    2 keyframe ranges configured\n",
            "    Blender object      Box\n",
            "    Render resolution   48px\n",
            "    Cell size           384x384 px\n",
            "Stage 1/4: Generation...\n",
            "  Pipeline error: Blend file not found: ",
        ],
    );
}

#[test]
fn the_end_of_the_input_ends_the_wizard() {
    let staging = tempfile::tempdir().unwrap();
    let (_, result) = talk(staging.path(), &["1", "a"]);
    assert!(matches!(result, Err(Stop::Closed)));
}
