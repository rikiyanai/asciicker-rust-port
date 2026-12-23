//! The map being played: which one, where its files are, loading it and changing it.
//!
//! A map is loaded on a thread of its own, complete with meshes, sprites and shadows, and
//! then replaces the one before in a single frame.

mod known;
pub mod load;
pub mod trains;

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use asciicker_sim::a3d::{Geometry, MinimapMarker};
use asciicker_sim::map_data::{MapData, PlayerStart};
use bevy::prelude::*;

use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::sprite_atlas::SpriteRegistry;

pub use known::{MapEntry, available_maps};
use load::{LoadError, LoadedMap, Progress, load_map};
use trains::{TrainOptions, Trains, move_trains};

/// Which map to play. Writing to it loads that map, even if it is the same one again.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct MapChoice {
    /// A file, or its path in `assets` or `assets/a3d`. `None` is the original map.
    pub map: Option<String>,
    /// For what the map does not say about the start.
    pub start: StartOptions,
    /// Searched for meshes before the folders of the game. Relative to the folder that
    /// contains `assets`.
    pub mesh_root: Option<PathBuf>,
    pub trains: TrainOptions,
}

/// Defaults for maps without a start, and the water level (raw height).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StartOptions {
    pub pos: [Option<f32>; 3],
    pub yaw: Option<f32>,
    pub dir: Option<f32>,
    pub water: Option<f32>,
}

impl MapChoice {
    fn from_environment() -> Self {
        let text = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        let number = |name| text(name)?.trim().parse().ok();
        Self {
            map: text("A3D_MAP"),
            start: StartOptions {
                pos: [
                    "ASCIICKER_SPAWN_X",
                    "ASCIICKER_SPAWN_Y",
                    "ASCIICKER_SPAWN_Z",
                ]
                .map(number),
                yaw: number("ASCIICKER_SPAWN_YAW"),
                dir: number("ASCIICKER_SPAWN_DIR"),
                water: number("ASCIICKER_WATER_LEVEL"),
            },
            mesh_root: text("ASCIICKER_ACTIVE_MESH_ROOT").map(PathBuf::from),
            trains: TrainOptions {
                routes: text("ASCIICKER_TRAIN_ROUTES").map(PathBuf::from),
                time_offset_s: number("ASCIICKER_TRAIN_TIME_OFFSET_S")
                    .unwrap_or(0.0)
                    .into(),
            },
        }
    }
}

/// The map that is loaded. Changes when another one takes its place, together with
/// `RuntimeTerrain`, `RuntimeWorld`, `RuntimeMaterials` and `MeshRegistry`.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct CurrentMap {
    pub path: PathBuf,
    pub geometry: Geometry,
    /// From the map, the options or the defaults.
    pub start: PlayerStart,
    /// Raw height.
    pub water: f32,
    pub markers: Vec<MinimapMarker>,
    /// For the server. Its `player_start` is `start`.
    pub data: MapData,
}

#[derive(Resource, Default)]
pub enum MapStatus {
    #[default]
    Nothing,
    Loading(Loading),
    Ready,
    Failed(String),
}

pub struct Loading {
    thread: JoinHandle<Result<LoadedMap, LoadError>>,
    progress: Arc<Progress>,
}

impl MapStatus {
    /// From 0 to 1.
    pub fn progress(&self) -> f32 {
        match self {
            Self::Loading(loading) => loading.progress.fraction(),
            Self::Ready => 1.0,
            Self::Nothing | Self::Failed(_) => 0.0,
        }
    }
}

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<MapChoice>() {
            app.insert_resource(MapChoice::from_environment());
        }
        app.init_resource::<MapStatus>()
            .init_resource::<MeshRegistry>()
            .init_resource::<SpriteRegistry>()
            .add_systems(
                PreUpdate,
                (
                    start_loading.run_if(resource_changed::<MapChoice>),
                    finish_loading,
                )
                    .chain(),
            )
            .add_systems(PreUpdate, move_trains.run_if(resource_exists::<Trains>));
    }
}

fn start_loading(choice: Res<MapChoice>, mut status: ResMut<MapStatus>) {
    let progress = Arc::new(Progress::default());
    let thread = std::thread::spawn({
        let (choice, progress) = (choice.clone(), progress.clone());
        move || load_map(&choice, &progress)
    });
    *status = MapStatus::Loading(Loading { thread, progress });
}

fn finish_loading(
    mut commands: Commands,
    mut status: ResMut<MapStatus>,
    mut sprites: ResMut<SpriteRegistry>,
) {
    if !matches!(&*status, MapStatus::Loading(loading) if loading.thread.is_finished()) {
        return;
    }
    let MapStatus::Loading(loading) = std::mem::replace(&mut *status, MapStatus::Ready) else {
        return;
    };
    let result = loading.thread.join();
    match result.unwrap_or(Err(LoadError::Panicked)) {
        Ok(loaded) => {
            info!(
                "{}: {} patches, {} instances, {} meshes",
                loaded.map.path.display(),
                loaded.terrain.patch_count,
                loaded.world.instances.len(),
                loaded.meshes.loaded.len()
            );
            commands.insert_resource(loaded.terrain);
            commands.insert_resource(loaded.world);
            commands.insert_resource(RuntimeMaterials(loaded.materials));
            commands.insert_resource(loaded.meshes);
            commands.insert_resource(loaded.trains);
            commands.insert_resource(loaded.map);
            sprites.loaded.extend(loaded.sprites);
        }
        Err(error) => {
            error!("{error}");
            *status = MapStatus::Failed(error.to_string());
        }
    }
}

/// Folder that contains `assets`, as Bevy has it.
pub fn base_path() -> PathBuf {
    bevy::asset::io::file::FileAssetReader::get_base_path()
}

/// Whether `RuntimeTerrain` and the rest belong to the map that was chosen last.
pub fn is_ready(status: Res<MapStatus>) -> bool {
    matches!(*status, MapStatus::Ready)
}
