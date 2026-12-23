//! `--observe-render`: write what the game shows from a given view to files, without a
//! window.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;

use bevy::app::AppExit;
use bevy::asset::LoadState;
use bevy::prelude::*;
use bevy::time::Real;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli::{LaunchOptions, ObserveOptions, WorldGeometry};
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::WaterConfig;
use crate::render::assembly::AssemblyState;
use crate::render::camera::GameCamera;
use crate::render::config::RenderConfig;
use crate::screenshot::{Scene, decimals, inverse_length, world_is_loaded, write_json, write_xp};
use crate::system_sets::CharacterSet;
use crate::terminal::ansi::palette_index;
use crate::window::{CellLayout, base_cell_px};

/// What the camera sees. The JSON of a screenshot is one too.
#[derive(Resource, Deserialize, Debug, Clone, PartialEq)]
struct ViewTuple {
    camera: ViewCamera,
    light: ViewLight,
    water: i32,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
struct ViewCamera {
    pos: [f32; 3],
    yaw: f32,
    zoom: f32,
    perspective: bool,
    scene_shift: i32,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
struct ViewLight {
    dir: [f32; 3],
    ambience: f32,
}

/// The states of the trains for the files, a JSON array.
#[derive(Resource)]
pub struct ObservedTrains(pub Value);

pub struct ObservePlugin;

impl Plugin for ObservePlugin {
    fn build(&self, app: &mut App) {
        let options = app.world().resource::<LaunchOptions>();
        let layout = CellLayout::new(base_cell_px(options), options.window_size);
        app.insert_resource(layout)
            .insert_resource(RenderConfig {
                ascii_width: layout.grid[0],
                ascii_height: layout.grid[1],
            })
            .insert_resource(AsciiCellGrid::new(layout.grid[0], layout.grid[1]))
            .insert_resource(ObservedTrains(json!([])))
            .add_systems(Startup, read_view)
            .add_systems(Update, stop_without_map)
            .add_systems(
                PostUpdate,
                (hold_time, look_at_view.run_if(resource_exists::<ViewTuple>))
                    .chain()
                    .after(crate::actors::follow_local_player)
                    .before(CharacterSet::SpritePush),
            )
            .add_systems(Last, write_pictures.run_if(world_is_loaded));
    }
}

fn read_view(
    options: Res<LaunchOptions>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let observe = options.observe.as_ref();
    let Some(path) = observe.and_then(|observe| observe.view_tuple.as_ref()) else {
        return;
    };
    let view = std::fs::read(path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|error| error.to_string()));
    match view {
        Ok::<ViewTuple, _>(view) => commands.insert_resource(view),
        Err(error) => {
            let path = path.display();
            eprintln!("OBSERVE_RENDER_VIEW_TUPLE_PARSE_FAIL path={path} error={error}");
            exit.write(AppExit::error());
        }
    }
}

fn stop_without_map(
    assembly: Res<AssemblyState>,
    assets: Res<AssetServer>,
    mut exit: MessageWriter<AppExit>,
) {
    let map = assembly.a3d_handle.as_ref();
    if let Some(LoadState::Failed(error)) = map.map(|map| assets.load_state(map)) {
        eprintln!("The map can not be loaded: {error}");
        exit.write(AppExit::error());
    }
}

/// Pictures show waves and animations at time zero.
fn hold_time(mut time: ResMut<Time>, mut water: ResMut<WaterConfig>) {
    *time = Time::default();
    water.ripple_time = 0.0;
}

fn look_at_view(
    view: Res<ViewTuple>,
    config: Res<RenderConfig>,
    mut camera: ResMut<GameCamera>,
    mut water: ResMut<WaterConfig>,
) {
    camera.pos = view.camera.pos;
    camera.yaw = view.camera.yaw;
    camera.zoom = view.camera.zoom;
    camera.perspective = view.camera.perspective;
    camera.scene_shift = [view.camera.scene_shift / 2, 0];
    camera.light_dir = inverse_length(view.light.dir);
    camera.light_ambient = view.light.ambience;
    water.water_z = view.water as f32;
    let (width, height) = (config.sample_width() as f64, config.sample_height() as f64);
    camera.update(width, height);
    camera.extract_frustum_planes(width, height);
}

#[derive(Default)]
struct Progress {
    written: u32,
    /// When the world was loaded.
    start_s: Option<f64>,
}

fn write_pictures(
    scene: Scene,
    layout: Res<CellLayout>,
    trains: Res<ObservedTrains>,
    time: Res<Time<Real>>,
    mut progress: Local<Progress>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(observe) = &scene.options.observe else {
        return;
    };
    if progress.written == observe.frames {
        return;
    }
    if observe.frames > 1 {
        let now = time.elapsed_secs_f64();
        let start = *progress.start_s.get_or_insert(now);
        let due = observe.delay_s + observe.interval_s * progress.written as f64;
        if now - start < due {
            return;
        }
    }
    let result = write_picture(observe, progress.written, &scene, &layout, &trains.0);
    progress.written += 1;
    match result {
        Err(error) => {
            eprintln!("No picture in {}: {error}", observe.out_dir.display());
            progress.written = observe.frames;
            exit.write(AppExit::error());
        }
        Ok(()) if progress.written == observe.frames => {
            exit.write(AppExit::Success);
        }
        Ok(()) => {}
    }
}

fn write_picture(
    observe: &ObserveOptions,
    index: u32,
    scene: &Scene,
    layout: &CellLayout,
    trains: &Value,
) -> io::Result<()> {
    let dir = &observe.out_dir;
    std::fs::create_dir_all(dir)?;
    let suffix = if observe.frames > 1 {
        format!("-{index}")
    } else {
        String::new()
    };
    let xp = dir.join(format!("source-shot{suffix}.xp"));
    let cells = dir.join(format!("source-resolved-cells{suffix}.jsonl"));
    let size = [scene.grid.width, scene.grid.height];
    let is_spherical = scene.options.world_geometry == WorldGeometry::Spherical;
    let report = json!({
        "version": 1,
        "stamp": 0,
        "size": {"width": size[0], "height": size[1]},
        "map_path": scene.options.map_path(),
        "camera": scene.camera_json(),
        "light": {"dir": scene.light().map(decimals), "ambience": scene.ambience()},
        "water": scene.water(),
        "render_report": {"s3_active": is_spherical as u8},
        "cell_px": [layout.cell_px, layout.cell_px],
        "shot_index": index,
        "player_pos": scene.player_pos(),
        "trains": trains,
    });
    write_xp(&xp, &scene.grid)?;
    write_json(&dir.join(format!("source-shot{suffix}.json")), &report)?;
    write_cells(&cells, &scene.grid)?;
    let states = json!({
        "shot_index": index,
        "grid": size,
        "player_pos": scene.player_pos(),
        "trains": trains,
    });
    let mut log = std::fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("train-states.jsonl"))?;
    writeln!(log, "{states}")?;
    println!(
        "OBSERVE_RENDER_OK output_dir={} shot_xp={} resolved_cells={} view_tuple={} schema_version={}",
        dir.display(),
        xp.display(),
        cells.display(),
        observe
            .view_tuple
            .as_deref()
            .unwrap_or(Path::new(""))
            .display(),
        observe.schema_version
    );
    Ok(())
}

/// One line per cell, the lowest row first.
fn write_cells(path: &Path, grid: &AsciiCellGrid) -> io::Result<()> {
    let mut lines = String::new();
    for y in 0..grid.height {
        for x in 0..grid.width {
            let (glyph, fg, bg) = grid.cell_at(x, y);
            let (fg, bg) = (palette_index(fg), palette_index(bg));
            writeln!(
                lines,
                "{{\"x\":{x},\"y\":{y},\"glyph_codepoint\":{glyph},\"fg_palette_idx\":{fg},\"bg_palette_idx\":{bg},\"spare\":255}}"
            )
            .expect("strings accept everything");
        }
    }
    std::fs::write(path, lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_are_read_from_the_json_of_a_screenshot() {
        let shot = r#"{
            "version": 1, "stamp": 5, "size": {"width": 80, "height": 25}, "map_path": null,
            "camera": {"pos": [1.5, -2.0, 300.0], "yaw": 45.0, "zoom": 1.0,
                       "perspective": true, "scene_shift": 4, "cam_shift": 0},
            "player": {"pos": [0, 0, 0], "dir": 0},
            "light": {"dir": [0.7071, 0.0, 0.7071], "ambience": 0.5},
            "water": 55
        }"#;
        let view: ViewTuple = serde_json::from_str(shot).unwrap();
        assert_eq!(view.camera.pos, [1.5, -2.0, 300.0]);
        assert_eq!((view.camera.scene_shift, view.water), (4, 55));
        assert!(serde_json::from_str::<ViewTuple>(r#"{"water": 55}"#).is_err());
    }

    #[test]
    fn light_survives_the_scaling_of_the_camera() {
        let [x, y, z] = inverse_length([1.0, 0.0, 1.0]);
        assert_eq!([x, y, z], GameCamera::default().light_dir);
        assert_eq!(inverse_length([x, y, z]), [1.0, 0.0, 1.0]);
    }
}
