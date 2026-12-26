//! The game in a browser. The page of `web/` starts it.

use asciicker_engine::app::add_game;
use asciicker_engine::cli::{Command, LaunchOptions};
use asciicker_engine::files;
use asciicker_engine::settings::{MAX_NAME, Settings};
use asciicker_engine::ui::menu::Session;
use asciicker_engine::web::{self, Page, Request};
use asciicker_engine::window::{GridWindowPlugin, primary_window};
use bevy::asset::AssetMetaCheck;
use bevy::asset::io::{AssetSourceBuilder, AssetSourceId};
use bevy::prelude::*;
use wasm_bindgen::prelude::*;

/// Enough for every map of the menu but NUMABE TOWN, which needs 783 MB. The original map needs 257.
const MEMORY: usize = 320 << 20;

/// Memory grows in many small steps otherwise, and some browsers copy all of it each time. Safari
/// on an iPhone closed the page of Y92 for that. What is freed here stays with the game.
fn reserve_memory() {
    let mut memory = Vec::<u8>::new();
    // If the browser refuses, it grows as before.
    let _ = memory.try_reserve_exact(MEMORY);
    // Without this the compiler leaves both out.
    std::hint::black_box(memory.as_ptr());
}

/// Starts the game with the files of the base pack and the list of maps. It shows itself in the
/// element `#game`. Without a server the player is alone.
#[wasm_bindgen]
pub fn play(
    page: Page,
    files: &[u8],
    maps: &str,
    player: &str,
    server: Option<String>,
    map: Option<String>,
    skin: &str,
) -> Result<(), String> {
    reserve_memory();
    web::add_files(files)?;
    web::set_maps(maps)?;
    let options = LaunchOptions {
        command: Command::Play,
        auto_start: true,
        map,
        skin: Some(skin.to_string()),
        ..default()
    };
    let mut app = App::new();
    app.register_asset_source(
        AssetSourceId::Default,
        AssetSourceBuilder::new(|| Box::new(files::asset_reader())),
    );
    let assets = AssetPlugin {
        meta_check: AssetMetaCheck::Never,
        ..default()
    };
    let window = WindowPlugin {
        primary_window: Some(primary_window(&options)),
        ..default()
    };
    app.add_plugins(DefaultPlugins.set(window).set(assets));
    add_game(&mut app, options);
    // Not as an option: who wants to play with others must not end up alone if that fails.
    app.insert_resource(session_on(server));
    app.add_plugins(GridWindowPlugin);
    web::add_page(&mut app, page);
    app.world_mut().resource_mut::<Settings>().name = short(player);
    app.run();
    Ok(())
}

/// Starts another game when the last one has ended.
#[wasm_bindgen]
pub fn play_again(player: &str, server: Option<String>, map: Option<String>, skin: &str) {
    web::request(Request {
        name: short(player),
        skin: skin.to_string(),
        session: session_on(server),
        map,
    });
}

fn session_on(server: Option<String>) -> Session {
    match server {
        Some(address) => Session::Join { address },
        None => Session::Single,
    }
}

fn short(name: &str) -> String {
    name.chars().take(MAX_NAME).collect()
}
