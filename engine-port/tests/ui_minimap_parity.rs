//! Compares the minimap, cell by cell, with the C++ "Classic CP437" runtime, on the real
//! map.

#[allow(dead_code)]
#[path = "common/scene.rs"]
mod scene;
#[path = "common/ui_recording.rs"]
mod ui_recording;

use asciicker_engine::render::assembly::{MeshRegistry, RuntimeMaterials};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::ui::data::{ActorKind, LocalVitals, MapMarker, RemoteActor};
use asciicker_engine::ui::minimap::Minimap;
use asciicker_engine::world::RuntimeWorld;
use ui_recording::compare;

fn markers(x: f32, y: f32) -> Vec<MapMarker> {
    let long = "A label that is much wider than the whole map";
    [
        ("Building_7.002", "Hidden", 200., 100., 0x0B, b'B', 1),
        ("far_mill.001", "", 340., 100., 0x0C, b'M', 1),
        ("mill", "Near mill", 150., 100., 0x0D, b'M', 0),
        ("pub", "PPub", -400., -200., 0x0E, b'P', 1),
        ("same cell", "Never drawn", -399., -201., 0x0E, b'X', 1),
        ("long", long, 0., 260., 0x0A, b'L', 0),
        ("right edge", "", 700., -100., 0x0F, b'R', 0),
        ("numabe_station", "", 500., 100., 0x2A, b'S', 1),
        ("beside_the-player", "", 60., 10., 0x31, b'b', 0),
        ("outside", "", 900., 0., 0x31, b'o', 0),
        ("corner", "SW", -767., -383., 0x31, b'c', 0),
    ]
    .map(|(name, label, dx, dy, fg, glyph, kind)| MapMarker {
        name: name.into(),
        label: label.into(),
        pos: [x + dx, y + dy],
        fg,
        glyph,
        kind,
    })
    .to_vec()
}

fn actors(x: f32, y: f32) -> Vec<RemoteActor> {
    let actor = |kind, n: i32, pos, is_alive| RemoteActor {
        kind,
        name: format!("{n}").into(),
        pos,
        is_alive,
        lag_ms: None,
        sprite: String::new(),
    };
    let creatures = (0..6).map(|n| {
        let kind = [ActorKind::Creature, ActorKind::Enemy][n as usize % 2];
        let at = [x + 90. * n as f32 - 300., y + 60. * n as f32 - 100., 0.];
        actor(kind, n, at, true)
    });
    let players = (0..6).map(|n| {
        let at = [x + 90. * n as f32 - 300., y - 50. * n as f32 + 100., 0.];
        actor(ActorKind::Player, n, at, n != 2)
    });
    creatures.chain(players).collect()
}

#[test]
fn minimap() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let views = [
        (8., 10., 90., true),
        (120.5, -40.25, 270., false),
        (-350., 220., 90., false),
        (600., 600., 270., true),
    ];
    compare("minimap", |name, cells| {
        let (x, y, dir, has_places) = views[name.parse::<usize>().unwrap()];
        let local = LocalVitals {
            pos: [x, y, 123.456],
            dir,
            yaw: -30.25,
            ..Default::default()
        };
        let map = Minimap {
            local: &local,
            zoom: 1.5,
            planet: None,
            actors: &actors(x, y),
            markers: &if has_places {
                markers(x, y)
            } else {
                Vec::new()
            },
            water: 55.,
            terrain: world.resource::<RuntimeTerrain>(),
            materials: &world.resource::<RuntimeMaterials>().0,
            world: world.resource::<RuntimeWorld>(),
            meshes: &world.resource::<MeshRegistry>().loaded,
        };
        map.paint(cells);
    });
}
