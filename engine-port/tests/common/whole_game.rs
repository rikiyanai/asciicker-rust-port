//! The whole game without a window and sound, as the program puts it together.

use std::time::{Duration, Instant};

use asciicker_engine::actors::ActorsPlugin;
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::audio::ActorSound;
use asciicker_engine::game::GamePlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::input::InputPlugin;
use asciicker_engine::maps::{MapChoice, MapPlugin, StartOptions};
use asciicker_engine::output::AsciiOutputPlugin;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::CpuRasterizerPlugin;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::session::SessionPlugin;
use asciicker_engine::settings::SettingsPlugin;
use asciicker_engine::terminal::HeadlessPlugins;
use asciicker_engine::terrain::TerrainPlugin;
use asciicker_engine::ui::UiPlugin;
use asciicker_engine::world::WorldPlugin;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowEvent;

const FRAME: Duration = Duration::from_micros(16_667);

/// On the ground at a place, or where the map says.
pub fn start_at(place: Option<[f32; 2]>) -> StartOptions {
    let [x, y] = [0, 1].map(|i| place.map(|place| place[i]));
    StartOptions {
        pos: [x, y, None],
        ..default()
    }
}

/// Loads the map and waits until the game is played on it.
pub fn begin(choice: MapChoice, size: [u32; 2]) -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins {
        window: [240, 135],
        assets: AssetPlugin::default(),
    })
    .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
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
        InputPlugin,
        UiPlugin,
        SettingsPlugin { is_saved: false },
    ));
    app.finish();
    app.cleanup();
    app.insert_resource(choice)
        .insert_resource(RenderConfig {
            ascii_width: size[0],
            ascii_height: size[1],
        })
        .insert_resource(AsciiCellGrid::new(size[0], size[1]));
    app.update();
    let mut next = app.world_mut().resource_mut::<NextState<GameState>>();
    next.set(GameState::Loading);
    let start = Instant::now();
    while *app.world().resource::<State<GameState>>().get() != GameState::Playing {
        assert!(start.elapsed().as_secs() < 120, "the game does not begin");
        app.update();
    }
    println!("the game begins after {:.1?}", start.elapsed());
    // Sprites are still being read.
    for _ in 0..300 {
        app.update();
    }
    app
}

/// Presses `W` and does not let go.
pub fn walk(app: &mut App) {
    app.world_mut()
        .write_message(WindowEvent::KeyboardInput(KeyboardInput {
            key_code: KeyCode::KeyW,
            logical_key: Key::Character("w".into()),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        }));
}
