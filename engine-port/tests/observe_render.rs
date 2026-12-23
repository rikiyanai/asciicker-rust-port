//! Runs the program with `--observe-render` and compares the picture with the runtime's.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::asset_loader::a3d_terrain::parse_terrain_section;
use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::cli::{LaunchOptions, ObserveOptions};
use asciicker_engine::game::GamePlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::input::Action;
use asciicker_engine::maps::{MapPlugin, default_map_file};
use asciicker_engine::observe::ObservePlugin;
use asciicker_engine::output::AsciiOutputPlugin;
use asciicker_engine::render::CpuRasterizerPlugin;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::terminal::HeadlessPlugins;
use asciicker_engine::terrain::{RuntimeTerrain, TerrainPlugin};
use asciicker_engine::ui::UiCells;
use asciicker_engine::ui::data::LocalVitals;
use asciicker_engine::world::WorldPlugin;
use bevy::prelude::*;
use serde_json::{Value, json};

/// `runtime_parity` compares more views, and more strictly.
const MIN_EQUAL: f64 = 0.99;

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("written file")).expect("JSON")
}

/// The view `spawn_perspective` of tests/golden/cp437_frames, and an empty folder.
fn view_in(folder: &str, z: f64) -> PathBuf {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let view = json!({
        "camera": {"pos": [0, 15, z], "yaw": 45, "zoom": 1, "perspective": true, "scene_shift": 0},
        "light": {"dir": [1, 0, 1], "ambience": 0.5},
        "water": 55,
    });
    std::fs::write(out.join("view.json"), view.to_string()).unwrap();
    out
}

/// *.akm is ignored, so a fresh checkout has only a few.
fn lacks_meshes() -> bool {
    let meshes = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/meshes");
    let is_incomplete = meshes.read_dir().unwrap().count() < 100;
    if is_incomplete {
        eprintln!("NOT COMPARED with the runtime: assets/meshes is incomplete");
    }
    is_incomplete
}

fn default_terrain() -> RuntimeTerrain {
    let map = std::fs::read(default_map_file()).unwrap();
    RuntimeTerrain::build_from_parsed(&parse_terrain_section(&map).unwrap().0)
}

#[test]
fn the_view_of_a_tuple_is_written() {
    if lacks_meshes() {
        return;
    }
    let terrain = default_terrain();
    let height = |x, y| terrain.interpolate_height(x, y).unwrap() * HEIGHT_SCALE as f64;
    let out = view_in("observe", height(0.0, 15.0));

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
    // The map does not say where players start, so they begin on the ground.
    let [x, y, player_z] = [0, 1, 2].map(|i| report["player_pos"][i].as_f64().unwrap());
    assert!((player_z - height(x, y)).abs() < 1.0, "{player_z}");
    let xp = std::fs::metadata(out.join("source-shot.xp")).unwrap();
    assert_eq!(xp.len(), 16 + 240 * 135 * 10);

    let cells = std::fs::read_to_string(out.join("source-resolved-cells.jsonl")).unwrap();
    assert_eq!(cells.lines().count(), 240 * 135);
}

/// The runtime's frame has no players, creatures, items and interface, so here the program is
/// put together without them.
#[test]
fn the_world_looks_like_that_of_the_runtime() {
    if lacks_meshes() {
        return;
    }
    let z = default_terrain().interpolate_height(0.0, 15.0).unwrap() * HEIGHT_SCALE as f64;
    let out = view_in("observe_world", z);
    let options = LaunchOptions {
        observe: Some(ObserveOptions {
            out_dir: out.clone(),
            view_tuple: Some(out.join("view.json")),
            schema_version: String::new(),
            frames: 1,
            interval_s: 0.0,
            delay_s: 0.0,
        }),
        window_size: [2880, 1620],
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins {
        window: options.window_size,
        assets: AssetPlugin::default(),
    })
    .insert_resource(options)
    .init_resource::<LocalVitals>()
    .init_resource::<UiCells>()
    .add_message::<Action>()
    .add_plugins((
        AssetLoaderPlugin,
        MapPlugin,
        WorldPlugin,
        TerrainPlugin,
        CpuRasterizerPlugin,
        AsciiOutputPlugin,
        GamePlugin,
        ObservePlugin,
    ))
    .add_systems(Startup, |mut state: ResMut<NextState<GameState>>| {
        state.set(GameState::Playing);
    });
    app.world_mut().resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
    assert!(app.run().is_success());

    let mut expected = Vec::new();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/cp437_frames/spawn_perspective.cells.gz");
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
