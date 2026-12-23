//! Instances of an A3D map.
//!
//! `asciicker_sim::a3d` reads the file.

use asciicker_sim::a3d;

use super::error::AssetError;

pub use a3d::{DEFAULT_MATERIAL_KEY, Instance as WorldInstance, ItemId};

#[derive(Debug, Clone)]
pub struct A3dWorld {
    pub format_version: u32,
    pub instances: Vec<WorldInstance>,
}

/// Read the world, which goes on to the end of `data`.
pub fn parse_world_section(data: &[u8]) -> Result<A3dWorld, AssetError> {
    let world = a3d::read_world(data)?;
    Ok(A3dWorld {
        format_version: world.version,
        instances: world.instances,
    })
}
