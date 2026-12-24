//! Servers in this process that others can join, with or without a player here.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use asciicker_sim::protocol::TICK_US;
use asciicker_sim::transport::{Limits, ServerAddress, WsServer, WsServerConfig};

use super::rules::Rules;
use crate::cli::LaunchOptions;
use crate::maps::load::{Progress, load_map};
use crate::maps::{MapChoice, shared_name};
use crate::physics::environment::MapSurroundings;

/// Accepts players at `addr`. The address 0.0.0.0 admits them from everywhere. `page` is the folder
/// with the browser client that it hands out.
pub fn listen(
    addr: SocketAddr,
    max_players: u8,
    page: Option<PathBuf>,
) -> Result<WsServer, String> {
    WsServer::bind(WsServerConfig {
        addr,
        max_players: max_players.into(),
        keepalive: true,
        limits: Limits::default(),
        page,
    })
    .map_err(|error| format!("{addr} cannot be used: {error}"))
}

/// Where a player in this process finds the server.
pub fn own_address(server: &WsServer) -> ServerAddress {
    let address = server.local_addr();
    let host = match address.ip() {
        ip if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        ip => ip,
    };
    ServerAddress {
        user: None,
        host: host.to_string(),
        port: address.port(),
        path: "/ws/y8/".to_string(),
    }
}

/// Runs a server without a player until the process is told to end.
pub fn run(options: &LaunchOptions) -> Result<(), String> {
    let choice = MapChoice::from(options);
    let loaded = load_map(&choice, &Progress::default()).map_err(|error| error.to_string())?;
    let surroundings = MapSurroundings::new(&loaded.terrain, &loaded.world, &loaded.meshes);
    let page = options.web.clone();
    let transport = listen(options.listen_address(), options.max_players, page)?;
    transport.announce_map(&shared_name(&loaded.map.path));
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
    server.break_blocks = options.break_blocks;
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
