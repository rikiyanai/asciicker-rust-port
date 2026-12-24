//! The game with everything but a way to show it.

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;

use crate::actors::ActorsPlugin;
use crate::asset_loader::AssetLoaderPlugin;
use crate::audio::AsciickerAudioPlugin;
use crate::cli::{Command, LaunchOptions};
use crate::game::GamePlugin;
use crate::game::state::GameState;
use crate::input::InputPlugin;
use crate::maps::{MapChoice, MapPlugin};
use crate::output::AsciiOutputPlugin;
use crate::render::CpuRasterizerPlugin;
use crate::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use crate::screenshot::ScreenshotPlugin;
use crate::script::ScriptPlugin;
use crate::session::SessionPlugin;
use crate::settings::{Settings, SettingsPlugin};
use crate::terrain::TerrainPlugin;
use crate::ui::UiPlugin;
use crate::ui::menu::Session;
use crate::window::DisplayCommandsPlugin;
use crate::world::WorldPlugin;

/// Needs the plugins of Bevy first, and one that shows the cells afterwards.
pub fn add_game(app: &mut App, options: LaunchOptions) {
    let settings = SettingsPlugin {
        // Recordings must look the same for everyone.
        is_saved: options.observe.is_none(),
    };
    let session = match (&options.server, options.command) {
        (Some(address), _) => Session::Join {
            address: address.clone(),
        },
        (None, Command::Host) => Session::Host {
            address: options.listen_address(),
            max_players: options.max_players,
        },
        _ => Session::Single,
    };
    app.insert_resource(MapChoice::from(&options))
        .insert_resource(options.clone())
        .insert_resource(session);
    // IMPORTANT: Each plugin is registered independently.
    // None of these plugins add each other as sub-plugins.
    // Bevy panics on duplicate plugins.
    // CpuRasterizerPlugin BEFORE AsciiOutputPlugin -- AsciiOutputPlugin
    // needs RenderConfig (inserted by CpuRasterizerPlugin.build()).
    app.add_plugins((
        FrameTimeDiagnosticsPlugin::default(),
        AssetLoaderPlugin,
        MapPlugin,
        WorldPlugin,
        TerrainPlugin,
        CpuRasterizerPlugin,
        AsciiOutputPlugin,
        ActorsPlugin,
        AsciickerAudioPlugin,
        GamePlugin,
        SessionPlugin,
        ScriptPlugin,
        DisplayCommandsPlugin,
        ScreenshotPlugin,
        (InputPlugin, UiPlugin, settings),
    ));
    if let Some(skin) = &options.skin {
        app.world_mut().resource_mut::<Settings>().skin = skin.clone();
    }
    if options.classic_renderer {
        app.world_mut().resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
    }
    if options.auto_start {
        app.add_systems(Startup, |mut state: ResMut<NextState<GameState>>| {
            state.set(GameState::Loading);
        });
    }
}
