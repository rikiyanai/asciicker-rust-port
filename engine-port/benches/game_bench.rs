//! How long the server and a frame of the whole game take on the maps that are played most,
//! without a window and sound.
//!
//! ```bash
//! cargo bench --bench game_bench          # all maps
//! cargo bench --bench game_bench -- town  # only this one
//! # Another size than 240x135:
//! GAME_BENCH_GRID=480x270 cargo bench --bench game_bench
//! ```

#[path = "../tests/common/whole_game.rs"]
mod whole_game;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use asciicker_engine::input::Intent;
use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::pipeline::PipelineTiming;
use asciicker_engine::session::rules::Rules;
use asciicker_sim::client::{ClientSession, Control};
use asciicker_sim::protocol::{Contract, TICK_US};
use asciicker_sim::transport::MemoryServer;
use bevy::prelude::*;

const TICKS: usize = 900;
const FRAMES: usize = 600;

/// Name, file for `MapChoice`, where to start instead of where the map says, and the directions
/// to look in from there.
type Scene = (
    &'static str,
    Option<&'static str>,
    Option<[f32; 2]>,
    &'static [f32],
);

const SCENES: [Scene; 7] = [
    ("original", None, None, &[45.0]),
    ("campus", Some("a3d/numabe/sbu_work.a3d"), None, &[45.0]),
    (
        "sphere",
        Some("a3d/numabe/game_map_y8_s3_local.a3d"),
        None,
        &[45.0],
    ),
    // `scripts/fetch_numabe.sh` gets it.
    (
        "town",
        Some("a3d/numabe_town/output.a3d"),
        None,
        &[0.0, 180.0],
    ),
    // `scripts/import_y92_maps.py` makes them. The castle is far from the start, which is that of
    // the original map.
    (
        "castle",
        Some("a3d/castle_island.a3d"),
        Some([-233.0, 535.0]),
        &[0.0, 180.0],
    ),
    (
        "statues",
        Some("a3d/statue_garden.a3d"),
        None,
        &[0.0, 180.0],
    ),
    (
        "sculptures",
        Some("a3d/sculpture_garden.a3d"),
        None,
        &[0.0, 180.0],
    ),
];

fn main() {
    // `cargo bench` passes `--bench`.
    let wanted = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let grid = std::env::var("GAME_BENCH_GRID").unwrap_or("240x135".into());
    let (width, height) = grid.split_once('x').expect("WIDTHxHEIGHT");
    let size = [width, height].map(|v| v.parse().expect("WIDTHxHEIGHT"));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for (name, map, start, yaws) in SCENES {
        if wanted.as_ref().is_some_and(|wanted| wanted != name) {
            continue;
        }
        if map.is_some_and(|map| !assets.join(map).exists()) {
            println!("{name}: the map is missing");
            continue;
        }
        println!("{name}:");
        let choice = MapChoice {
            map: map.map(str::to_string),
            start: whole_game::start_at(start),
            ..default()
        };
        for players in [1, 5, 50] {
            measure_server(&choice, players);
        }
        measure_frames(choice, size, yaws);
    }
}

fn report(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |percent| times[(times.len() - 1) * percent / 100];
    println!(
        "{what}: {:.2} ms (median, 95%: {:.2}, worst: {:.2})",
        at(50),
        at(95),
        at(100)
    );
}

fn measure(run: impl FnOnce()) -> f64 {
    let start = Instant::now();
    run();
    start.elapsed().as_secs_f64() * 1e3
}

/// Everyone walks and turns now and then.
fn measure_server(choice: &MapChoice, players: u8) {
    let loaded = load_map(choice, &Progress::default()).expect("map");
    let start = Instant::now();
    let surroundings = MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes);
    println!("copying the map takes {:.1?}", start.elapsed());

    let transport = MemoryServer::new(players.into());
    let mut clients: Vec<_> = (0..players)
        .map(|i| {
            let connector = transport.connector();
            let connect = Box::new(move || Box::new(connector.connect()) as _);
            ClientSession::new(connect, Contract::numabe(), &format!("player{i}"), "")
        })
        .collect();
    let rules = Rules::new(players, false, loaded.map.geometry, &loaded.terrain);
    let mut server = rules.serve(&loaded.map, Arc::new(surroundings), Box::new(transport));
    let mut times = Vec::new();
    for tick in 0..TICKS {
        for (i, client) in clients.iter_mut().enumerate() {
            client.update(tick as u64 * TICK_US);
            client.control(Control {
                force: [0.0, 1.0, 0.0],
                yaw: ((i * 40 + tick / 60 * 100) % 360) as f32,
                ..default()
            });
        }
        times.push(measure(|| server.update(Duration::from_micros(TICK_US))));
    }
    assert!(clients.iter().all(|client| client.me().is_some()));
    report(
        &format!("a tick of the server with {players} players"),
        times,
    );
}

fn measure_frames(choice: MapChoice, size: [u32; 2], yaws: &[f32]) {
    let mut app = whole_game::begin(choice, size);
    for &yaw in yaws {
        app.world_mut().resource_mut::<Intent>().yaw = yaw;
        report_frames(&mut app, &format!("at rest, looking to {yaw}"));
    }
    whole_game::walk(&mut app);
    report_frames(&mut app, "while walking");
}

fn report_frames(app: &mut App, what: &str) {
    let (mut whole, mut renderer) = (Vec::new(), Vec::new());
    for _ in 0..FRAMES {
        whole.push(measure(|| app.update()));
        let timing = app.world().resource::<PipelineTiming>();
        renderer.push(timing.total_us as f64 / 1e3);
    }
    report(&format!("a frame {what}"), whole);
    report("  of which the renderer", renderer);
}
