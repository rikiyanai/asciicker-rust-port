//! How long the server and a frame of the whole game take on the maps that are played most,
//! without a window and sound.
//!
//! ```bash
//! cargo bench --bench game_bench          # all maps
//! cargo bench --bench game_bench -- town  # only this one
//! # Another size than 240x135:
//! GAME_BENCH_GRID=480x270 cargo bench --bench game_bench
//! ```

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use asciicker_engine::actors::ActorsPlugin;
use asciicker_engine::asset_loader::AssetLoaderPlugin;
use asciicker_engine::audio::ActorSound;
use asciicker_engine::game::GamePlugin;
use asciicker_engine::game::state::GameState;
use asciicker_engine::input::{InputPlugin, Intent};
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::maps::{MapChoice, MapPlugin};
use asciicker_engine::output::AsciiOutputPlugin;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::CpuRasterizerPlugin;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::PipelineTiming;
use asciicker_engine::session::SessionPlugin;
use asciicker_engine::session::hosting::Rules;
use asciicker_engine::settings::SettingsPlugin;
use asciicker_engine::terminal::HeadlessPlugins;
use asciicker_engine::terrain::TerrainPlugin;
use asciicker_engine::ui::UiPlugin;
use asciicker_engine::world::WorldPlugin;
use asciicker_sim::client::{ClientSession, Control};
use asciicker_sim::protocol::{Contract, TICK_US};
use asciicker_sim::transport::MemoryServer;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowEvent;

const TICKS: usize = 900;
const FRAMES: usize = 600;
const FRAME: Duration = Duration::from_micros(16_667);

/// Name, file for `MapChoice` and the directions to look in from the start.
const MAPS: [(&str, Option<&str>, &[f32]); 4] = [
    ("original", None, &[45.0]),
    ("campus", Some("a3d/numabe/sbu_work.a3d"), &[45.0]),
    (
        "sphere",
        Some("a3d/numabe/game_map_y8_s3_local.a3d"),
        &[45.0],
    ),
    // `scripts/fetch_numabe.sh` gets it.
    ("town", Some("a3d/numabe_town/output.a3d"), &[0.0, 180.0]),
];

fn main() {
    // `cargo bench` passes `--bench`.
    let wanted = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let grid = std::env::var("GAME_BENCH_GRID").unwrap_or("240x135".into());
    let (width, height) = grid.split_once('x').expect("WIDTHxHEIGHT");
    let size = [width, height].map(|v| v.parse().expect("WIDTHxHEIGHT"));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for (name, map, yaws) in MAPS {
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
    let mut server = rules.serve(
        &loaded.map.data,
        Arc::new(surroundings),
        Box::new(transport),
    );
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

    for &yaw in yaws {
        app.world_mut().resource_mut::<Intent>().yaw = yaw;
        report_frames(&mut app, &format!("at rest, looking to {yaw}"));
    }
    app.world_mut()
        .write_message(WindowEvent::KeyboardInput(KeyboardInput {
            key_code: KeyCode::KeyW,
            logical_key: Key::Character("w".into()),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        }));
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
