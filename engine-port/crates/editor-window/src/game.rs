//! The game that runs in the editor, on the map as it is now.

use std::path::{Path, PathBuf};

use asciicker_editor::canvas::Cell;
use asciicker_editor::document::FileError;
use asciicker_editor::session::Editor;
use asciicker_editor::view::{extent, middle_height};
use asciicker_engine::actors::ActorsPlugin;
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::audio::{ActorSound, SoundCue};
use asciicker_engine::cli::LaunchOptions;
use asciicker_engine::game::GamePlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::game::weather::{Snowfall, Weather};
use asciicker_engine::input::InputPlugin;
use asciicker_engine::maps::{MapChoice, MapPlugin};
use asciicker_engine::output::AsciiOutputPlugin;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::CpuRasterizerPlugin;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::session::SessionPlugin;
use asciicker_engine::settings::{Settings, SettingsPlugin};
use asciicker_engine::terminal::HeadlessPlugins;
use asciicker_engine::terrain::TerrainPlugin;
use asciicker_engine::ui::UiPlugin;
use asciicker_engine::ui::data::LocalVitals;
use asciicker_engine::ui::menu::Session;
use asciicker_engine::window::{CellLayout, DisplayCommandsPlugin};
use asciicker_engine::world::WorldPlugin;
use asciicker_sim::a3d::VISUAL_CELLS;
use asciicker_sim::map_data::PlayerStart;
use asciicker_sim::movement::{Mount, MoveInput, MoveState, STEP_US, StepWorld, step};
use asciicker_sim::skins::Skins;
use bevy::asset::UnapprovedPathMode;
use bevy::prelude::*;
use bevy::window::WindowEvent;

use crate::scene::{Scene, from_grid};

/// How far above the ground one starts on a map that does not say where.
const DROP: f32 = 200.0;
const WATER: f32 = 55.0;

/// What of the editor the game was started with.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Origin {
    terrain: u64,
    world: u64,
    skin: u16,
    enemies: bool,
}

pub struct Game {
    app: App,
    origin: Origin,
    /// For the map, which the game reads from a file.
    folder: PathBuf,
    /// Tells the files of several starts apart.
    starts: u32,
    weather: i32,
}

impl Drop for Game {
    fn drop(&mut self) {
        // What is left there does no harm.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Game {
    /// `size` is in cells.
    pub fn new(editor: &Editor, enemies: bool, size: [i32; 2]) -> Result<Self, FileError> {
        let folder = format!("asciiid-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder)?;
        let mut game = Self {
            app: app(size.map(|v| v.max(1) as u32)),
            origin: Origin::of(editor, enemies),
            folder,
            starts: 0,
            weather: 0,
        };
        game.start(editor, enemies, start(editor))?;
        Ok(game)
    }

    fn start(
        &mut self,
        editor: &Editor,
        enemies: bool,
        start: Option<PlayerStart>,
    ) -> Result<(), FileError> {
        self.starts += 1;
        let path = self.folder.join(format!("{}.a3d", self.starts));
        let mut map = editor.document.to_map();
        map.start = start;
        if !enemies {
            map.generators = None;
        }
        editor.document.save_as(&path, &map)?;
        let mut skins = Skins::built_in().choices();
        let skin = skins.find(|(_, skin)| skin.profile == editor.skin);
        let world = self.app.world_mut();
        world.resource_mut::<Settings>().skin = skin.map_or("", |(alias, _)| alias).into();
        world.insert_resource(MapChoice {
            map: Some(path.to_string_lossy().into_owned()),
            mesh_root: editor.path.as_deref().and_then(meshes_beside),
            ..default()
        });
        let mut state = world.resource_mut::<NextState<GameState>>();
        state.set(GameState::Loading);
        self.origin = Origin::of(editor, enemies);
        Ok(())
    }

    /// Start again at the same place if the map or the skin is another one by now.
    pub fn follow(&mut self, editor: &Editor, enemies: bool) -> Result<(), FileError> {
        if self.origin == Origin::of(editor, enemies) {
            return Ok(());
        }
        let world = self.app.world();
        let is_playing = *world.resource::<State<GameState>>().get() == GameState::Playing;
        let here = world.resource::<LocalVitals>();
        let here = is_playing.then_some(PlayerStart {
            pos: here.pos,
            yaw: here.yaw,
            dir: here.dir,
        });
        self.start(editor, enemies, here.or_else(|| start(editor)))
    }

    /// One frame. What it shows is by rows, from the top.
    pub fn update(&mut self, editor: &mut Editor, events: Vec<WindowEvent>) -> Vec<Cell> {
        let world = self.app.world_mut();
        world.write_message_batch(events);
        let mut weather = world.resource_mut::<Weather>();
        if self.weather != editor.weather {
            weather.snowfall = SNOWFALLS[editor.weather.clamp(0, 3) as usize];
        }
        self.app.update();
        let world = self.app.world();
        let snowfall = world.resource::<Weather>().snowfall;
        let state = SNOWFALLS.iter().position(|&other| other == snowfall);
        editor.weather = state.unwrap_or(0) as i32;
        self.weather = editor.weather;
        from_grid(world.resource::<AsciiCellGrid>())
    }

    pub fn weather(&self) -> &Weather {
        self.app.world().resource::<Weather>()
    }

    pub fn state(&self) -> GameState {
        *self.app.world().resource::<State<GameState>>().get()
    }

    pub fn player(&self) -> &LocalVitals {
        self.app.world().resource::<LocalVitals>()
    }
}

impl Origin {
    fn of(editor: &Editor, enemies: bool) -> Self {
        Self {
            terrain: editor.document.terrain.revision,
            world: editor.document.world.revision,
            skin: editor.skin,
            enemies,
        }
    }
}

const SNOWFALLS: [Snowfall; 4] = [
    Snowfall::Clear,
    Snowfall::Light,
    Snowfall::Heavy,
    Snowfall::Blizzard,
];

/// The game as in its own window, but without sound, menu settings of the user and picture.
fn app(size: [u32; 2]) -> App {
    let assets = AssetPlugin {
        unapproved_path_mode: UnapprovedPathMode::Allow,
        ..default()
    };
    let mut app = App::new();
    app.add_plugins(
        HeadlessPlugins {
            window: size,
            assets,
        }
        .build()
        // The editor has one, if any.
        .disable::<bevy::app::TerminalCtrlCHandlerPlugin>(),
    )
    .insert_resource(LaunchOptions::default())
    .insert_resource(Session::Single)
    .insert_resource(RenderConfig {
        ascii_width: size[0],
        ascii_height: size[1],
    })
    .insert_resource(CellLayout::new(1, size))
    .add_message::<SoundCue>()
    .add_message::<ActorSound>()
    .add_plugins((
        AssetLoaderPlugin,
        MapPlugin,
        WorldPlugin,
        TerrainPlugin,
        CpuRasterizerPlugin,
        AsciiOutputPlugin,
        ActorsPlugin,
        GamePlugin,
        SessionPlugin,
        DisplayCommandsPlugin,
        InputPlugin,
        UiPlugin,
        SettingsPlugin { is_saved: false },
    ));
    app.finish();
    app.cleanup();
    app
}

/// The folder with meshes that belongs to a map.
fn meshes_beside(map: &Path) -> Option<PathBuf> {
    let folder = std::path::absolute(map).ok()?.with_file_name("meshes");
    folder.is_dir().then_some(folder)
}

/// Where the player starts: as the map says, else above its middle if there is land. `None`
/// leaves it to the game.
fn start(editor: &Editor) -> Option<PlayerStart> {
    let document = &editor.document;
    document.start.or_else(|| {
        let [x0, y0, x1, y1] = extent(document)?;
        let size = VISUAL_CELLS as f32;
        let patch = [x0 + x1, y0 + y1].map(|sum| (sum / 2.0 / size).floor());
        let height = middle_height(document, patch[0] as i32, patch[1] as i32)?;
        Some(PlayerStart {
            pos: [
                (patch[0] + 0.5) * size,
                (patch[1] + 0.5) * size,
                f32::from(height) + DROP,
            ],
            yaw: editor.view.yaw,
            dir: 0.0,
        })
    })
}

/// Let somebody walk straight on from the start for a second and a half, and tell how far that
/// leads.
pub fn walk(editor: &Editor, scene: &Scene) -> String {
    const TIME_US: u64 = 91 * 16_666;
    let is_from_map = editor.document.start.is_some();
    let start = start(editor).unwrap_or(PlayerStart {
        pos: editor.view.pos,
        yaw: editor.view.yaw,
        dir: 0.0,
    });
    let (terrain, world, meshes) = scene.runtime();
    let map = MapSurroundings::new(terrain, world, meshes);
    let input = MoveInput {
        force: [0.0, 1.0, 0.0],
        yaw: start.yaw,
        jump: false,
        fly: false,
    };
    let mut state = MoveState::standing(start.pos);
    state.yaw = start.yaw;
    let mut is_grounded = false;
    for i in 1..=TIME_US / STEP_US {
        let world = StepWorld {
            map: &map,
            blocks: &[],
            sphere: None,
            water: WATER,
            time_us: i * STEP_US,
        };
        let (next, result) = step(&state, &input, Mount::None, &world);
        is_grounded = result.grounded;
        state = next;
    }
    let text = |[x, y, z]: [f32; 3]| format!("({x:.3},{y:.3},{z:.3})");
    let (before, after) = (start.pos, state.pos);
    let delta = [0, 1, 2].map(|i| after[i] - before[i]);
    format!(
        "used_player_start={} spawn={} before={} after={} delta={} moved_xy={:.3} grounded={}",
        i32::from(is_from_map),
        text(start.pos),
        text(before),
        text(after),
        text(delta),
        delta[0].hypot(delta[1]),
        i32::from(is_grounded)
    )
}
