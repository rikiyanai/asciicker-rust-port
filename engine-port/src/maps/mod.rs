//! The map being played: which one, where its files are, loading it and changing it.
//!
//! A map is loaded on a thread of its own, complete with meshes, sprites and shadows, and
//! then replaces the one before in a single frame.

mod known;
pub mod load;
pub mod trains;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use asciicker_sim::a3d::{Geometry, MinimapMarker};
use asciicker_sim::map_data::{MapData, PlayerStart};
use bevy::platform::cell::SyncCell;
use bevy::prelude::*;

use crate::cli::LaunchOptions;
use crate::files::base_path;
use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::sprite_atlas::SpriteRegistry;

pub use known::{LOCAL_MAP, MapEntry, available_maps, find_shared, shared_name};
use load::{LoadError, LoadedMap, Progress};
use trains::{TrainOptions, Trains, move_trains};

/// Which map to play. Writing to it loads that map, even if it is the same one again.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct MapChoice {
    /// A file, or its path in `assets` or `assets/a3d`. `None` is the original map.
    pub map: Option<String>,
    /// Instead of what the map says.
    pub start: StartOptions,
    /// Searched for meshes before the folders of the game. Relative to the folder that
    /// contains `assets`.
    pub mesh_root: Option<PathBuf>,
    pub trains: TrainOptions,
    /// Lay out the structures that nobody has approved yet too.
    pub has_candidates: bool,
}

/// Where the game starts, and the water level (raw height). `None` leaves it to the map or the
/// defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StartOptions {
    pub pos: [Option<f32>; 3],
    pub yaw: Option<f32>,
    pub dir: Option<f32>,
    pub water: Option<f32>,
}

impl From<&LaunchOptions> for MapChoice {
    fn from(options: &LaunchOptions) -> Self {
        Self {
            map: options.map.clone(),
            start: options.start.clone(),
            has_candidates: options.new_structures,
            mesh_root: options.mesh_root.clone(),
            trains: TrainOptions {
                routes: options.train_routes.clone(),
                time_offset_s: options.train_time_offset_s.into(),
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
    result: SyncCell<Receiver<Result<LoadedMap, LoadError>>>,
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
        app.init_resource::<MapChoice>()
            .init_resource::<MapStatus>()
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
    let (sender, result) = channel();
    load_aside(choice.clone(), progress.clone(), sender);
    let result = SyncCell::new(result);
    *status = MapStatus::Loading(Loading { result, progress });
}

#[cfg(target_arch = "wasm32")]
use crate::web::load_aside;

#[cfg(not(target_arch = "wasm32"))]
fn load_aside(
    choice: MapChoice,
    progress: Arc<Progress>,
    result: std::sync::mpsc::Sender<Result<LoadedMap, LoadError>>,
) {
    std::thread::spawn(move || {
        // Nobody listens any more if another map was chosen.
        let _ = result.send(load::load_map(&choice, &progress));
    });
}

fn finish_loading(
    mut commands: Commands,
    mut status: ResMut<MapStatus>,
    mut sprites: ResMut<SpriteRegistry>,
) {
    let MapStatus::Loading(loading) = status.bypass_change_detection() else {
        return;
    };
    let result = match loading.result.get().try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err(LoadError::Panicked),
    };
    match result {
        Ok(loaded) => {
            *status = MapStatus::Ready;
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

/// The file of the original map, which is played without another choice.
pub fn default_map_file() -> PathBuf {
    known::map_file(&base_path(), None)
}

/// Whether `RuntimeTerrain` and the rest belong to the map that was chosen last.
pub fn is_ready(status: Res<MapStatus>) -> bool {
    matches!(*status, MapStatus::Ready)
}
