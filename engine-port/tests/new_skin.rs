//! A skin that nobody has heard of, from files alone: it can be chosen, fights, wears gear and
//! rides, and everything of that can be seen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asciicker_engine::actors::sheets::{ActorSkins, MARKER, Pieces};
use asciicker_engine::actors::{Actor, ActorsPlugin, GameTick};
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::game::state::GameState;
use asciicker_engine::render::assembly::poll_sprites;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::{SpriteQueue, is_invisible};
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::appearance::{Appearance, Entry, Life};
use asciicker_sim::catalog::{self, item_id, kind, mount_id, slot};
use asciicker_sim::client::ClientSession;
use asciicker_sim::creatures::mounted;
use asciicker_sim::map_data::{MapData, MapItem, PlayerStart};
use asciicker_sim::movement::testing::Flat;
use asciicker_sim::protocol::Contract;
use asciicker_sim::server::{Rng, Server, ServerConfig};
use asciicker_sim::skins::Skins;
use asciicker_sim::transport::MemoryServer;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;

/// Looks and moves like the adventurer, but has none of his drawn sheets.
const PROFILE: &str = r#"{
    "skin": 140, "profile": 240, "slug": "newcomer_player", "alias": "newcomer",
    "kinds": ["idle_walk", "attack", "death"],
    "gear": {"is_model": true}
}"#;
const BODIES: [(&str, &str); 6] = [
    ("player-0000", "stand"),
    ("plydie-0000", "death"),
    ("skins/adventurer/attack", "attack"),
    ("skins/adventurer/wolf-rider", "wolf-rider"),
    ("skins/adventurer/wolf-attack-rider", "wolf-attack-rider"),
    ("skins/adventurer/bee-rider", "bee-rider"),
];

/// A folder that vanishes with this.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn assets_with_newcomer() -> (Folder, &'static Skins) {
    let name = format!("asciicker_new_skin_{}", std::process::id());
    let folder = Folder(std::env::temp_dir().join(name));
    let sprites = folder.0.join("sprites");
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sprites");
    copy(&original, &sprites);
    let own = sprites.join("skins/newcomer");
    std::fs::create_dir_all(&own).unwrap();
    for (from, family) in BODIES {
        let from = original.join(format!("{from}.xp"));
        std::fs::copy(from, own.join(format!("{family}.xp"))).unwrap();
    }
    std::fs::write(own.join("profile.json"), PROFILE).unwrap();
    let skins = Skins::read_folder(&sprites).unwrap();
    (folder, Box::leak(Box::new(skins)))
}

/// Plays with this skin on a server until the newcomer wears everything and rides.
fn fights_and_rides(skins: &'static Skins) {
    let start = [10.5, 20.5, 100.0];
    let gear = [
        item_id::SWORD,
        item_id::HELMET,
        item_id::ARMOUR,
        item_id::SHIELD,
        item_id::WOLF,
    ];
    let item = |(i, &definition): (usize, &u16)| MapItem {
        definition,
        style: 0,
        pos: start,
        story_id: i as i32 + 1,
    };
    let map = MapData {
        player_start: Some(PlayerStart {
            pos: start,
            yaw: 0.0,
            dir: 0.0,
        }),
        items: gear.iter().enumerate().map(item).collect(),
        ..MapData::default()
    };
    let transport = MemoryServer::new(2);
    let connector = transport.connector();
    let config = ServerConfig {
        max_players: 2,
        contract: Contract::numabe(),
        sphere: None,
        fly: false,
        skins,
    };
    let ground = Arc::new(Flat(100));
    let mut server = Server::new(config, map, ground, Box::new(transport), Rng::new(1));
    let connect = Box::new(move || Box::new(connector.connect()) as _);
    let mut client = ClientSession::new(connect, Contract::numabe(), "Ann", "NEWCOMER");
    let mut now = 0;
    let mut play = |client: &mut ClientSession, ticks: u32| {
        let mut kinds = Vec::new();
        for _ in 0..ticks {
            now += 33_334;
            client.update(now);
            server.update(Duration::from_micros(33_334));
            client.update(now);
            kinds.extend(client.me().map(|me| me.state.presentation_kind));
        }
        kinds
    };
    play(&mut client, 5);
    let look = client.world().appearance(client.id().unwrap()).unwrap();
    assert_eq!((look.profile, look.skin), (240, 140));
    assert_eq!(look.subject_key, "newcomer_player");
    for id in 1..=gear.len() as u16 {
        client.pick_up(id);
        play(&mut client, 3);
    }
    let look = client.world().appearance(client.id().unwrap()).unwrap();
    let mut worn: Vec<u16> = look.entries.iter().map(|entry| entry.item).collect();
    worn.sort_unstable();
    let mut gear = gear.to_vec();
    gear.sort_unstable();
    assert_eq!((worn, look.mount), (gear, mount_id::WOLF));
    client.attack();
    assert!(play(&mut client, 5).contains(&kind::ATTACK));
}

fn cells(atlas: &SpriteAtlas) -> Vec<[u8; 4]> {
    let cells = atlas.frames.iter().flatten();
    let seen = cells.map(|cell| {
        if is_invisible(cell) {
            return [0; 4];
        }
        // The same picture can be written with the colors in the other place.
        let [fg, bk, gl] = match cell.gl {
            220 => [cell.bk, cell.fg, 223],
            222 => [cell.bk, cell.fg, 221],
            219 => [cell.fg, cell.fg, 0],
            0 | 32 | 255 => [cell.bk, cell.bk, 0],
            _ => [cell.fg, cell.bk, cell.gl],
        };
        let gl = if fg == bk { 0 } else { gl };
        [fg, bk, gl, cell.spare]
    });
    seen.collect()
}

#[test]
fn a_skin_is_added_with_files_alone() {
    let (folder, skins) = assets_with_newcomer();
    fights_and_rides(skins);

    let mut app = App::new();
    let assets = AssetPlugin {
        file_path: folder.0.to_string_lossy().into_owned(),
        ..default()
    };
    app.add_plugins((
        MinimalPlugins,
        assets,
        StatesPlugin,
        AssetLoaderPlugin,
        ActorsPlugin,
    ))
    .insert_resource(ActorSkins(skins))
    .insert_state(GameState::Playing)
    .init_resource::<SpriteRegistry>()
    .init_resource::<RuntimeWorld>()
    .init_resource::<SpriteQueue>()
    .init_resource::<GameCamera>()
    .init_resource::<RenderConfig>()
    .insert_resource(GameTick(9))
    .add_systems(Update, poll_sprites);

    // Everything that the newcomer can be seen as.
    let looks: Vec<(Appearance, u16)> = skins
        .all_looks()
        .filter(|(appearance, ..)| appearance.skin == 140)
        .map(|(appearance, kind, _)| (appearance, kind))
        .collect();
    let weapons = |weapon| {
        let is_it = |look: &&(Appearance, u16)| {
            look.1 == kind::ATTACK && look.0.entry(slot::WEAPON).map(|e| e.item) == weapon
        };
        looks.iter().filter(is_it).count()
    };
    // On foot and on every mount, with every choice of helmet, armour and shield.
    let choices = (1 + catalog::MOUNTS.len()) * 8;
    let attacks = [weapons(None), weapons(Some(item_id::SWORD))];
    assert_eq!(attacks, [choices; 2]);
    for (appearance, kind) in &looks {
        let mut actor = Actor {
            appearance: appearance.clone(),
            life: Life::Alive,
            ..default()
        };
        actor.presentation.kind = *kind;
        app.world_mut().spawn(actor);
    }
    let started = Instant::now();
    loop {
        app.update();
        let world = app.world();
        let is_loading = world.resource::<Pieces>().is_loading();
        if !is_loading && world.resource::<SpriteRegistry>().pending.is_empty() {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    app.world_mut().resource_mut::<SpriteQueue>().clear();
    app.update();
    let entries: Vec<_> = app
        .world_mut()
        .resource_mut::<SpriteQueue>()
        .drain()
        .collect();
    assert_eq!(entries.len(), looks.len());
    assert!(entries.iter().all(|entry| entry.sprite_name != MARKER));

    // It is the adventurer under another name, so it has to look like his drawn sheets.
    let sprites = &app.world().resource::<SpriteRegistry>().loaded;
    let xp = |name: &str| {
        let bytes = std::fs::read(folder.0.join(format!("sprites/{name}.xp"))).unwrap();
        parse_xp(&bytes).unwrap()
    };
    // Nobody has drawn riders of creatures.
    let is_drawn = |look: &&(Appearance, u16)| mounted(look.0.mount).is_none();
    for (appearance, kind) in looks.iter().filter(is_drawn) {
        let name = |look: &Appearance| skins.look(look, *kind).unwrap().sheet.name();
        let mine = name(appearance);
        let mut adventurer = appearance.clone();
        adventurer.skin = 101;
        let drawn = name(&adventurer);
        let expected = match drawn.strip_suffix("+swoosh") {
            Some(bee) => {
                let swoosh = xp(&bee.replace("bigbee", "attack"));
                let swoosh = SpriteAtlas::swoosh(&swoosh, true).unwrap();
                let bee = SpriteAtlas::from_xp(&xp(bee)).unwrap();
                let made = &sprites[&mine];
                // The common swoosh differs by a few cells from that of some combinations.
                let drawn = SpriteAtlas::with_swoosh(&bee, 1, &swoosh);
                let pairs = cells(made).into_iter().zip(cells(&drawn));
                let different = pairs.filter(|(a, b)| a != b).count();
                assert!(different < 80, "{mine}: {different}");
                continue;
            }
            None => SpriteAtlas::from_xp(&xp(&drawn)).unwrap(),
        };
        let made = &sprites[&mine];
        assert_eq!(made.layout, expected.layout, "{mine}");
        let pairs = cells(made).into_iter().zip(cells(&expected));
        let different = pairs.filter(|(a, b)| a != b).count();
        // Beside the bare rider the drawn mounts have holes, see `tests/gear_layers.rs`.
        let holes = match drawn.as_str() {
            "wolfie-0000" => 36,
            "bigbee-0000" => 44,
            _ => 0,
        };
        assert!(different <= holes, "{mine} is not {drawn}: {different}");
    }

    // Without one of its files the skin is refused, or can do less.
    let own = folder.0.join("sprites/skins/newcomer");
    std::fs::remove_file(own.join("attack.xp")).unwrap();
    let skins = Skins::read_folder(&folder.0.join("sprites")).unwrap();
    let mut look = Appearance::default();
    look.apply_profile(skins.requested("newcomer"));
    look.wear(Entry::worn(catalog::item(item_id::HELMET).unwrap()));
    assert!(skins.is_complete(&look));
    look.wear(Entry::worn(catalog::item(item_id::SWORD).unwrap()));
    assert!(!skins.is_complete(&look));
    std::fs::remove_file(own.join("stand.xp")).unwrap();
    assert!(Skins::read_folder(&folder.0.join("sprites")).is_err());
}
