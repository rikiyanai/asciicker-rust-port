//! Runs `ActorsPlugin` with the real asset files, but without a window.

use std::time::{Duration, Instant};

use asciicker_engine::actors::items::{HeldPreview, WorldItem, WorldItems};
use asciicker_engine::actors::sheets::{self, Pieces};
use asciicker_engine::actors::{Actor, ActorsPlugin, GameTick, LocalPlayer};
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::render::assembly::poll_sprites;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::PlacedMeshes;
use asciicker_engine::render::sprite_atlas::SpriteRegistry;
use asciicker_engine::render::sprite_blit::SpriteQueue;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::appearance::{Entry, Life};
use asciicker_sim::catalog::{self, item_id, kind, mount_id};
use asciicker_sim::skins::{Picture, Skins};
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
    .init_resource::<RuntimeWorld>()
    .init_resource::<SpriteQueue>()
    .init_resource::<GameCamera>()
    .init_resource::<RenderConfig>()
    .add_systems(Update, poll_sprites);
    app
}

#[test]
fn everything_an_actor_can_look_like_is_loaded() {
    let mut app = app();
    let mut wanted = Vec::new();
    for (_, _, look) in Skins::built_in().all_looks() {
        if let Picture::File(file) = look.sheet.recipe().picture {
            wanted.push(file);
        }
    }
    let looks = catalog::ITEMS.iter().flat_map(|item| item.looks());
    wanted.extend(looks.map(|look| look.sprite.to_string()));
    let started = Instant::now();
    loop {
        app.update();
        let world = app.world();
        let sprites = &world.resource::<SpriteRegistry>().loaded;
        let missing: Vec<_> = wanted
            .iter()
            .filter(|w| !sprites.contains_key(*w))
            .collect();
        if missing.is_empty() && !world.resource::<Pieces>().is_loading() {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "missing {missing:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    app.world_mut().resource_mut::<SpriteQueue>().clear();

    let mut actor = Actor {
        life: Life::Alive,
        pos: [3.0, 4.0, 50.0],
        ..default()
    };
    let skins = Skins::built_in();
    actor
        .appearance
        .apply_profile(skins.requested("adventurer"));
    actor.appearance.set_mount(mount_id::BEE);
    let sword = Entry::worn(catalog::item(item_id::SWORD).unwrap());
    actor.appearance.wear(sword);
    actor.presentation.kind = kind::ATTACK;
    let mut witch = actor.clone();
    witch.pos[0] = 9.0;
    witch.appearance.apply_profile(skins.requested("witch"));
    witch.appearance.set_mount(mount_id::BEE);
    witch.appearance.wear(sword);
    // Nobody has drawn this.
    let mut stranger = witch.clone();
    stranger.pos[0] = 15.0;
    stranger.appearance.skin = 7;
    app.world_mut().spawn(witch);
    app.world_mut().spawn(stranger);
    app.world_mut().spawn((actor, LocalPlayer));
    app.insert_resource(GameTick(9));
    let block = WorldItem {
        id: 3,
        definition: item_id::BLOCK,
        style: catalog::STYLE_DEFAULT,
        pos: [0.0; 3],
        is_placed: true,
        turn: 0,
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
    assert_eq!(entries.len(), 4);
    for expected in [
        ("bigbee-0001+swoosh", 0.0, true),
        ("witch_player:bee-rider+normal_sword+swoosh", 0.0, true),
        (sheets::MARKER, 0.0, true),
        ("item-shield", 111.0, false),
    ] {
        assert!(shown.contains(&expected), "{shown:?}");
    }
    let bees = entries.iter().filter(|e| e.sprite_name.contains("swoosh"));
    let frames: Vec<_> = bees.map(|bee| bee.frame).collect();
    assert_eq!(frames, [1, 1], "tick 9 of 8 frames in a loop");
    let placed = &world.resource::<PlacedMeshes>().0;
    assert_eq!(placed.len(), 2, "the preview looks like the block");
    assert_eq!(placed[0], placed[1]);
    assert_eq!(world.resource::<GameCamera>().pos, [3.0, 4.0, 50.0]);
}
