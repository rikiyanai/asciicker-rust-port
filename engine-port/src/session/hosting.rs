//! Servers in this process that others can join, with or without a player here.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use asciicker_sim::protocol::TICK_US;
use asciicker_sim::transport::{Limits, ServerAddress, WsServer, WsServerConfig};

use super::rules::Rules;
use crate::cli::LaunchOptions;
use crate::maps::MapChoice;
use crate::maps::load::{Progress, load_map};
use crate::physics::environment::MapSurroundings;

/// Accepts players at the address that the options name.
pub fn listen(options: &LaunchOptions, port: u16, max_players: u8) -> Result<WsServer, String> {
    WsServer::bind(WsServerConfig {
        addr: SocketAddr::from((options.listen, port)),
        max_players: max_players.into(),
        keepalive: true,
        limits: Limits::default(),
        page: options.web.clone(),
    })
    .map_err(|error| format!("Port {port} cannot be used: {error}"))
}

/// Where a player in this process finds the server.
pub fn own_address(server: &WsServer) -> ServerAddress {
    let port = server.local_addr().port();
    ServerAddress {
        user: None,
        host: Ipv4Addr::LOCALHOST.to_string(),
        port,
        path: "/ws/y8/".to_string(),
    }
}

/// Runs a server without a player until the process is told to end.
pub fn run(options: &LaunchOptions) -> Result<(), String> {
    let choice = MapChoice::from(options);
    let loaded = load_map(&choice, &Progress::default()).map_err(|error| error.to_string())?;
    let surroundings = MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes);
    let transport = listen(options, options.port, options.max_players)?;
    let address = transport.local_addr();
    let rules = Rules::new(
        options.max_players,
        options.fly,
        loaded.map.geometry,
        &loaded.terrain,
    );
    let mut server = rules.serve(
        &loaded.map.data,
        Arc::new(surroundings),
        Box::new(transport),
    );
    println!("{} on {address}", loaded.map.path.display());

    let is_ending = Arc::new(AtomicBool::new(false));
    ctrlc::set_handler({
        let is_ending = is_ending.clone();
        move || is_ending.store(true, Ordering::Relaxed)
    })
    .map_err(|error| error.to_string())?;

    let mut updated = Instant::now();
    let mut players = 0;
    while !is_ending.load(Ordering::Relaxed) {
        let now = Instant::now();
        server.update(now - updated);
        updated = now;
        if server.player_count() != players {
            players = server.player_count();
            println!("{players} of {} players", options.max_players);
        }
        std::thread::sleep(Duration::from_micros(TICK_US).saturating_sub(now.elapsed()));
    }
    server.shutdown();
    Ok(())
}
