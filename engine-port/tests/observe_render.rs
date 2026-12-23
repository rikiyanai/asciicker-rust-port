//! Runs the program with `--observe-render` and compares the picture with the runtime's.

use std::io::Read;
use std::path::Path;
use std::process::Command;

use asciicker_engine::asset_loader::a3d_terrain::parse_terrain_section;
use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::maps::default_map_file;
use asciicker_engine::terrain::RuntimeTerrain;
use serde_json::{Value, json};

/// The runtime's picture shows the world alone. Players, creatures, items, minimap and status
/// line cover 5.5 % of it here. `runtime_parity` compares the world alone and exactly.
const MIN_EQUAL: f64 = 0.93;

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("written file")).expect("JSON")
}

#[test]
fn the_view_of_a_tuple_is_written() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // *.akm is ignored, so a fresh checkout has only a few.
    if root.join("assets/meshes").read_dir().unwrap().count() < 100 {
        eprintln!("NOT COMPARED with the runtime: assets/meshes is incomplete");
        return;
    }
    let map = std::fs::read(default_map_file()).unwrap();
    let terrain = RuntimeTerrain::build_from_parsed(&parse_terrain_section(&map).unwrap().0);
    let z = terrain.interpolate_height(0.0, 15.0).unwrap() * HEIGHT_SCALE as f64;

    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("observe");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    // The view `spawn_perspective` of tests/golden/cp437_frames.
    let view = json!({
        "camera": {"pos": [0, 15, z], "yaw": 45, "zoom": 1, "perspective": true, "scene_shift": 0},
        "light": {"dir": [1, 0, 1], "ambience": 0.5},
        "water": 55,
    });
    std::fs::write(out.join("view.json"), view.to_string()).unwrap();

    let run = Command::new(env!("CARGO_BIN_EXE_asciicker"))
        .args(["--renderer", "classic_cp437", "--observe-render"])
        .arg(&out)
        .arg("--view-tuple")
        .arg(out.join("view.json"))
        // 240x135 cells.
        .env("ASCIICKER_WINDOW_SIZE", "2880x1620")
        .env("ASCIICKER_CELL_PX", "12")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{log}");
    assert!(log.contains("OBSERVE_RENDER_OK"), "{log}");

    let report = read_json(&out.join("source-shot.json"));
    assert_eq!(report["size"], json!({"width": 240, "height": 135}));
    assert_eq!(report["light"]["dir"], json!([1.0, 0.0, 1.0]));
    assert_eq!(report["water"], 55);
    // The map does not say where players start, so they begin on the ground, or swim above it.
    let [x, y, player_z] = [0, 1, 2].map(|i| report["player_pos"][i].as_f64().unwrap());
    let ground = terrain.interpolate_height(x, y).unwrap() * HEIGHT_SCALE as f64;
    let least = ground.min(55.0) - 40.0;
    assert!((least..ground.max(55.0) + 40.0).contains(&player_z), "{player_z}");
    let xp = std::fs::metadata(out.join("source-shot.xp")).unwrap();
    assert_eq!(xp.len(), 16 + 240 * 135 * 10);

    let mut expected = Vec::new();
    let golden = root.join("tests/golden/cp437_frames/spawn_perspective.cells.gz");
    flate2::read::GzDecoder::new(std::fs::File::open(golden).unwrap())
        .read_to_end(&mut expected)
        .unwrap();
    let cells = std::fs::read_to_string(out.join("source-resolved-cells.jsonl")).unwrap();
    let equal = cells
        .lines()
        .zip(expected.chunks(3))
        .filter(|(line, expected)| {
            let cell: Value = serde_json::from_str(line).unwrap();
            let names = ["glyph_codepoint", "fg_palette_idx", "bg_palette_idx"];
            let is_blank = matches!(expected[0], 0 | 32);
            (0..3).all(|i| i == 1 && is_blank || cell[names[i]] == expected[i])
        });
    let share = equal.count() as f64 / (240.0 * 135.0);
    println!("{:.2} % of the cells are equal", share * 100.0);
    assert!(share >= MIN_EQUAL, "only {share} of the cells are equal");
}
