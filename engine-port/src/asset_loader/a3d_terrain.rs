//! Terrain and materials of an A3D map.
//!
//! `asciicker_sim::a3d` reads the file.

use asciicker_sim::a3d;
use asciicker_sim::terrain_diagonals::settle_diagonals;

use super::error::AssetError;

pub use a3d::{MatCell, TerrainPatch};

/// All terrain patches of a map, ready to use.
#[derive(Debug, Clone)]
pub struct A3dTerrain {
    pub patches: Vec<TerrainPatch>,
}

impl A3dTerrain {
    /// The terrain of a map with these patches in its file.
    pub fn from_file(mut patches: Vec<TerrainPatch>) -> Self {
        settle_diagonals(&mut patches);
        Self { patches }
    }
}

/// 256 materials, each with 4 elevations x 16 shades.
#[derive(Debug, Clone)]
pub struct MaterialTable {
    pub materials: Vec<a3d::MaterialCells>,
}

/// Read the terrain at the start of `data`. Also returns its size, where the materials start.
pub fn parse_terrain_section(data: &[u8]) -> Result<(A3dTerrain, usize), AssetError> {
    let (patches, size) = a3d::read_terrain(data)?;
    Ok((A3dTerrain::from_file(patches), size))
}

/// Read the materials at the start of `data`. Also returns their size, where the world starts.
pub fn parse_material_section(data: &[u8]) -> Result<(MaterialTable, usize), AssetError> {
    let (materials, size) = a3d::read_materials(data)?;
    Ok((MaterialTable { materials }, size))
}
