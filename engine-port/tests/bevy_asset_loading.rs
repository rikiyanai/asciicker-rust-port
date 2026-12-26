//! Bevy App integration tests for asset loading through the AssetServer pipeline.
//!
//! Validates ASSET-06: assets load via `asset_server.load::<T>()` returning
//! typed `Handle<T>` with async loading and dependency tracking.

use bevy::prelude::*;

use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::asset_loader::xp_sprite::PackedSprite;

/// Build a Bevy App with minimal plugins and the AssetLoaderPlugin.
///
/// The `file_path` is set to `tests/golden` so that asset paths are relative
/// to the golden test asset directory.
fn build_test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: "tests/golden".to_string(),
            ..default()
        },
        AssetLoaderPlugin,
    ));
    app
}

/// Run the app until the given handle is loaded or max frames reached.
/// Returns true if the asset was loaded.
fn wait_for_load<A: Asset>(app: &mut App, handle: &Handle<A>, max_frames: usize) -> bool {
    let asset_server = app.world().resource::<AssetServer>().clone();
    for _ in 0..max_frames {
        app.update();
        if asset_server.is_loaded_with_dependencies(handle) {
            return true;
        }
    }
    false
}

#[test]
fn test_xp_sprite_loads_via_asset_server() {
    let mut app = build_test_app();

    let asset_server = app.world().resource::<AssetServer>().clone();
    let handle: Handle<PackedSprite> = asset_server.load("xp/item-apple.xp");

    assert!(
        wait_for_load(&mut app, &handle, 200),
        "XpSprite should load within 200 frames"
    );

    let sprites = app.world().resource::<Assets<PackedSprite>>();
    let sprite = sprites
        .get(&handle)
        .expect("the sprite should be accessible");
    let sprite = sprite.unpack();
    assert_eq!(sprite.width, 2);
    assert_eq!(sprite.height, 2);
    assert!(sprite.layers.len() >= 3);
}
