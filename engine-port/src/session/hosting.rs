//! Servers in this process: for the player alone, for others too, or without a player.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use asciicker_sim::a3d::Geometry;
use asciicker_sim::map_data::MapData;
use asciicker_sim::movement::Surroundings;
use asciicker_sim::movement::spherical::Sphere;
use asciicker_sim::protocol::{Contract, TICK_US};
use asciicker_sim::server::{Rng, Server, ServerConfig, WATER};
use asciicker_sim::transport::{Limits, ServerAddress, ServerTransport, WsServer, WsServerConfig};

use crate::asset_loader::constants::VISUAL_CELLS;
use crate::cli::LaunchOptions;
use crate::maps::MapChoice;
use crate::maps::load::{Progress, load_map};
use crate::physics::environment::MapSurroundings;
use crate::terrain::RuntimeTerrain;

/// What a server does differently from others.
pub struct Rules(ServerConfig);

impl Rules {
    pub fn new(max_players: u8, fly: bool, geometry: Geometry, terrain: &RuntimeTerrain) -> Self {
        let sphere = match geometry {
            Geometry::Flat => None,
            Geometry::Spherical => {
                let mut patches = Vec::with_capacity(terrain.patch_count);
                terrain.for_each_patch(|patch| {
                    let corner = [patch.x, patch.y].map(|p| p * VISUAL_CELLS as i32);
                    let highest = patch.height.iter().flatten().copied().max();
                    patches.push((corner, highest.unwrap_or(0)));
                });
                Sphere::around_land(patches.into_iter(), WATER)
            }
        };
        Self(ServerConfig {
            max_players,
            contract: Contract::numabe(),
            sphere,
            fly,
        })
    }

    pub fn serve(
        self,
        map: &MapData,
        surroundings: Arc<dyn Surroundings>,
        transport: Box<dyn ServerTransport>,
    ) -> Server {
        let seed = RandomState::new().hash_one(()) as u32;
        Server::new(self.0, map.clone(), surroundings, transport, Rng::new(seed))
    }
}

/// Accepts players at `addr`. The address 0.0.0.0 admits them from everywhere.
pub fn listen(addr: SocketAddr, max_players: u8) -> Result<WsServer, String> {
    WsServer::bind(WsServerConfig {
        addr,
        max_players: max_players.into(),
        keepalive: true,
        limits: Limits::default(),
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
    let transport = listen(options.listen_address(), options.max_players)?;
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
