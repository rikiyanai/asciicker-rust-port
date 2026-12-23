//! Pictures as `.xp` with the view that they show as `.json`, in the format of the runtime.

use std::fs;
use std::io::{self, BufWriter};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde_json::{Value, json};

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::cli::LaunchOptions;
use crate::commands::install_dir;
use crate::game::state::GameState;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::output::capture::write_shot_xp;
use crate::physics::PhysicsIO;
use crate::render::WaterConfig;
use crate::render::assembly::{AssemblyState, MeshRegistry};
use crate::render::camera::GameCamera;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::window::DisplayCommand;

/// Writes `shot.xp` and `shot.json` beside `assets/` on [`DisplayCommand::Screenshot`].
pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Last, take_screenshot.run_if(world_is_loaded));
    }
}

/// Whether the game is on and shows the whole map with its shadows. For systems after
/// `Update`.
pub fn world_is_loaded(
    state: Res<State<GameState>>,
    assembly: Res<AssemblyState>,
    meshes: Res<MeshRegistry>,
    sprites: Res<SpriteRegistry>,
) -> bool {
    !matches!(state.get(), GameState::MainMenu | GameState::Loading)
        && assembly.assembled
        && meshes.meshes.is_empty()
        && sprites.pending.is_empty()
}

/// Everything that a picture shows and the state behind it.
#[derive(SystemParam)]
pub struct Scene<'w> {
    pub grid: Res<'w, AsciiCellGrid>,
    pub options: Res<'w, LaunchOptions>,
    camera: Res<'w, GameCamera>,
    water: Res<'w, WaterConfig>,
    player: Res<'w, PhysicsIO>,
}

impl Scene<'_> {
    pub fn player_pos(&self) -> [Value; 3] {
        let [x, y, z] = self.player.pos;
        [x, y, z * HEIGHT_SCALE as f32].map(decimals)
    }

    pub fn camera_json(&self) -> Value {
        json!({
            "pos": self.camera.pos.map(decimals),
            "yaw": decimals(self.camera.yaw),
            "zoom": decimals(self.camera.zoom),
            "perspective": self.camera.perspective,
            // The runtime counts in half cells.
            "scene_shift": self.camera.scene_shift[0] * 2,
            "cam_shift": 0,
        })
    }

    /// `light_dir` is divided by its squared length. Dividing again restores it.
    pub fn light(&self) -> [f32; 3] {
        inverse_length(self.camera.light_dir)
    }

    pub fn ambience(&self) -> Value {
        decimals(self.camera.light_ambient)
    }

    pub fn water(&self) -> i32 {
        self.water.water_z as i32
    }
}

/// A vector divided by its squared length.
pub fn inverse_length(vector: [f32; 3]) -> [f32; 3] {
    let squared: f32 = vector.iter().map(|v| v * v).sum();
    vector.map(|v| v / squared)
}

/// Four decimals, as the runtime writes them.
pub fn decimals(value: f32) -> Value {
    json!((value as f64 * 1e4).round() / 1e4)
}

pub fn write_xp(path: &Path, grid: &AsciiCellGrid) -> io::Result<()> {
    write_shot_xp(&mut BufWriter::new(fs::File::create(path)?), grid)
}

pub fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    fs::write(path, format!("{value:#}\n"))
}

fn take_screenshot(
    mut commands: MessageReader<DisplayCommand>,
    mut first_frame_is_taken: Local<bool>,
    scene: Scene,
) {
    let mut is_wanted = commands.read().any(|&c| c == DisplayCommand::Screenshot);
    is_wanted |= scene.options.shot_on_first_frame && !*first_frame_is_taken;
    *first_frame_is_taken = true;
    if !is_wanted {
        return;
    }
    let dir = install_dir();
    let written = write_xp(&dir.join("shot.xp"), &scene.grid)
        .and_then(|()| write_json(&dir.join("shot.json"), &shot_json(&scene)));
    match written {
        Ok(()) => info!("Wrote shot.xp and shot.json to {}", dir.display()),
        Err(error) => error!("No screenshot in {}: {error}", dir.display()),
    }
}

fn shot_json(scene: &Scene) -> Value {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH);
    let light = Vec3::from(scene.light()).normalize_or_zero();
    json!({
        "version": 1,
        "stamp": stamp.unwrap_or_default().as_micros() as u64,
        "size": {"width": scene.grid.width, "height": scene.grid.height},
        "map_path": scene.options.map_path(),
        "camera": scene.camera_json(),
        "player": {"pos": scene.player_pos(), "dir": decimals(scene.player.yaw)},
        "light": {"dir": light.to_array().map(decimals), "ambience": scene.ambience()},
        "water": scene.water(),
    })
}
