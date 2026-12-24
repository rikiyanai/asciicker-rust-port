//! Compares the head-up display, cell by cell, with the C++ "Classic CP437" runtime.

#[path = "common/ui_recording.rs"]
mod ui_recording;

use std::time::Duration;

use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::render::sprite_atlas::SpriteAtlas;
use asciicker_engine::ui::data::{
    ActorKind, ConnectionState, LocalVitals, RemoteActor, RemoteActors,
};
use asciicker_engine::ui::{UiSprites, hud, labels};
use ui_recording::compare;

fn online(lag_ms: u32) -> ConnectionState {
    ConnectionState {
        is_online: true,
        lag_ms,
        max_players: 32,
        ..Default::default()
    }
}

#[test]
fn status_line() {
    compare("status", |name, cells| {
        let lag: i32 = name.parse().unwrap();
        let connection = match u32::try_from(lag) {
            Ok(lag_ms) => online(lag_ms),
            Err(_) => ConnectionState::default(),
        };
        hud::status(cells, &connection, (599 + 7 * lag) as u32);
    });
}

#[test]
fn ping() {
    compare("ping", |name, cells| {
        hud::ping(cells, name.parse().unwrap())
    });
}

#[test]
fn player_list() {
    let names = ["Ana", "sixteen letters!", "more than sixteen letters"];
    compare("players", |count, cells| {
        let actors = (0..count.parse().unwrap()).map(|i| RemoteActor {
            kind: ActorKind::Player,
            name: names[i % 3].into(),
            pos: [0.0; 3],
            is_alive: i % 2 == 0,
            lag_ms: Some(57),
            sprite: String::new(),
        });
        let mut actors: Vec<_> = actors.collect();
        // Creatures are not on the list.
        actors.extend(actors.first().cloned().map(|actor| RemoteActor {
            kind: ActorKind::Enemy,
            ..actor
        }));
        let local = LocalVitals::default();
        hud::player_list(cells, &online(57), &local, &RemoteActors(actors));
    });
}

#[test]
fn names() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sprites/player-0000.xp");
    let xp = parse_xp(&std::fs::read(path).unwrap()).unwrap();
    let player = SpriteAtlas::from_xp(&xp).unwrap();
    compare("names", |case, cells| {
        let case: usize = case.parse().unwrap();
        let (width, height) = (cells.width(), cells.height());
        let cell = [
            [width / 2, height / 2],
            [3, 20],
            [width - 2, height + 3],
            [width / 3, 0],
        ][case / 2];
        let anchor = if case < 4 { player.anchors[0][1] } else { 0 };
        let is_local = case.is_multiple_of(2);
        let name: &[u8] = if is_local { b"player" } else { b"Friend \x01" };
        labels::name(cells, cell, anchor, name, is_local);
    });
}

#[test]
fn damage_numbers() {
    compare("damage", |age, cells| {
        let age = Duration::from_micros(age.parse().unwrap());
        if age >= Duration::from_secs(1) {
            return;
        }
        let hits = [
            ([10, 12], 3.0, 7),
            ([cells.width() - 1, 9], 0.0, 250),
            ([0, 5], 0.5, 31),
            ([20, cells.height() - 1], 0.0, 1),
        ];
        for ([x, y], z, amount) in hits {
            let y = (y as f32 + (z + labels::damage_rise(age))).floor() as i32;
            labels::damage(cells, [x, y], amount, age);
        }
    });
}

#[test]
fn bars_and_buttons() {
    let sprites = UiSprites::default();
    compare("bars", |name, cells| {
        let (bars_pos, hp) = name.split_once('_').unwrap();
        let hp: i32 = hp.parse().unwrap();
        let local = LocalVitals {
            hp,
            max_hp: if hp == 50 { 0 } else { 100 },
            pos: [1234.55, -0.04, 377.25 * hp as f32],
            dir: 271.05,
            yaw: -44.96,
            ..Default::default()
        };
        hud::bars(cells, &sprites, bars_pos.parse().unwrap(), &local, 1.25);
    });
}
