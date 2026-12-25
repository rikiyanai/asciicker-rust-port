//! Servers in this process, whoever can join them.

use std::path::Path;
use std::sync::Arc;

use asciicker_sim::a3d::Geometry;
use asciicker_sim::creatures;
use asciicker_sim::movement::Surroundings;
use asciicker_sim::movement::spherical::Sphere;
use asciicker_sim::protocol::Contract;
use asciicker_sim::server::{Rng, Server, ServerConfig, TICKS_PER_SECOND, WATER};
use asciicker_sim::skins::Skins;
use asciicker_sim::transport::ServerTransport;

use crate::asset_loader::constants::VISUAL_CELLS;
use crate::maps::{CurrentMap, shared_name};
use crate::terrain::RuntimeTerrain;

/// Time to look around after joining and after each return: 5 seconds. On the Numabe map an enemy
/// is close enough to the start to come at once.
const PROTECTION: u32 = 5 * TICKS_PER_SECOND;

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
            skins: Skins::built_in(),
        })
    }

    pub fn serve(
        self,
        map: &CurrentMap,
        surroundings: Arc<dyn Surroundings>,
        transport: Box<dyn ServerTransport>,
    ) -> Server {
        let mut server = Server::new(
            self.0,
            map.data.clone(),
            surroundings,
            transport,
            Rng::new(seed()),
        );
        server.protection = PROTECTION;
        let name = shared_name(&map.path);
        let name = Path::new(&name).file_stem().unwrap_or_default();
        server.settle(creatures::of_map(&name.to_string_lossy()));
        server
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn seed() -> u32 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(()) as u32
}

/// The random state of `std` is always the same in a browser.
#[cfg(target_arch = "wasm32")]
fn seed() -> u32 {
    (js_sys::Math::random() * f64::from(u32::MAX)) as u32
}
