//! Runs `ActorsPlugin` with the real asset files, but without a window.

use std::time::{Duration, Instant};

use asciicker_engine::actors::items::{HeldPreview, WorldItem, WorldItems};
use asciicker_engine::actors::{Actor, ActorsPlugin, GameTick, LocalPlayer, sheets};
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::render::assembly::{MeshRegistry, poll_akm_meshes, poll_sprites};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::PlacedMeshes;
use asciicker_engine::render::sprite_atlas::SpriteRegistry;
use asciicker_engine::render::sprite_blit::SpriteQueue;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::appearance::{ENTRY_EQUIPPED, Entry, Life};
use asciicker_sim::catalog::{self, item_id, kind, mount_id, slot};
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        StatesPlugin,
        AssetLoaderPlugin,
        ActorsPlugin,
    ))
    .insert_state(GameState::Playing)
    .init_resource::<SpriteRegistry>()
    .init_resource::<MeshRegistry>()
    .init_resource::<RuntimeWorld>()
    .init_resource::<SpriteQueue>()
    .init_resource::<GameCamera>()
    .init_resource::<RenderConfig>()
    .add_systems(Update, (poll_sprites, poll_akm_meshes));
    app
}

#[test]
fn everything_an_actor_can_look_like_is_loaded() {
    let mut app = app();
    let mut wanted: Vec<String> = sheets::all_sheets().map(|s| sheets::name(&s)).collect();
    wanted.extend(catalog::ITEMS.iter().map(|item| item.sprite.to_string()));
    let started = Instant::now();
    loop {
        app.update();
        let world = app.world();
        let sprites = &world.resource::<SpriteRegistry>().loaded;
        let missing: Vec<_> = wanted
            .iter()
            .filter(|w| !sprites.contains_key(*w))
            .collect();
        let meshes = &world.resource::<MeshRegistry>().loaded;
        if missing.is_empty() && meshes.contains_key("legacy_yy_block_mesh.akm") {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "missing {missing:?}, {} meshes",
            meshes.len()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    app.world_mut().resource_mut::<SpriteQueue>().clear();

    let mut actor = Actor {
        life: Life::Alive,
        pos: [3.0, 4.0, 50.0],
        ..default()
    };
    actor.appearance.apply_profile(&catalog::PROFILES[0]);
    actor.appearance.set_mount(mount_id::BEE);
    actor.appearance.wear(Entry {
        slot: slot::WEAPON,
        item: item_id::SWORD,
        style: catalog::STYLE_DEFAULT,
        flags: ENTRY_EQUIPPED,
        instance: 0,
    });
    actor.presentation.kind = kind::ATTACK;
    app.world_mut().spawn((actor, LocalPlayer));
    app.insert_resource(GameTick(9));
    let block = WorldItem {
        id: 3,
        definition: item_id::BLOCK,
        pos: [0.0; 3],
        is_placed: true,
    };
    app.insert_resource(WorldItems(vec![
        block,
        WorldItem {
            definition: item_id::SHIELD,
            is_placed: false,
            ..block
        },
    ]));
    app.insert_resource(HeldPreview(Some(WorldItem {
        is_placed: false,
        ..block
    })));
    app.update();

    let world = app.world_mut();
    let entries: Vec<_> = world.resource_mut::<SpriteQueue>().drain().collect();
    let shown: Vec<_> = entries
        .iter()
        .map(|e| (e.sprite_name.as_str(), e.yaw, e.is_character))
        .collect();
    assert_eq!(entries.len(), 3);
    for expected in [
        ("bigbee-0001+swoosh", 0.0, true),
        ("item-shield", 111.0, false),
        ("legacy-yy-block-angles", 111.0, false),
    ] {
        assert!(shown.contains(&expected), "{shown:?}");
    }
    let bee = entries.iter().find(|e| e.is_character).unwrap();
    assert_eq!(bee.frame, 1, "tick 9 of 8 frames in a loop");
    assert_eq!(world.resource::<PlacedMeshes>().0.len(), 1);
    assert_eq!(world.resource::<GameCamera>().pos, [3.0, 4.0, 50.0]);
}
