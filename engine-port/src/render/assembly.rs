//! What a map brings for drawing beside its terrain and its instances.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::xp_sprite::PackedSprite;
use crate::render::material::Material;
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};

/// Meshes of the map by file name.
#[derive(Resource, Default)]
pub struct MeshRegistry {
    pub loaded: HashMap<String, AkmMesh>,
    /// File names of those that block no way, as leaves.
    pub walk_through: HashSet<String>,
}

/// The 256 materials of the terrain.
#[derive(Resource)]
pub struct RuntimeMaterials(pub Vec<Material>);

/// System that turns loaded XP files into sprite atlases. Sprites that fail to load
/// are dropped.
pub fn poll_sprites(
    mut registry: ResMut<SpriteRegistry>,
    files: Option<Res<Assets<PackedSprite>>>,
    asset_server: Option<Res<AssetServer>>,
) {
    let (Some(files), false) = (files, registry.pending.is_empty()) else {
        return;
    };
    let SpriteRegistry { pending, loaded } = &mut *registry;
    pending.retain(|name, handle| {
        if let Some(file) = files.get(&*handle) {
            match SpriteAtlas::from_xp(&file.unpack()) {
                Ok(atlas) => {
                    loaded.insert(name.clone(), atlas);
                }
                Err(error) => warn!("Sprite '{name}' will not be drawn: {error}"),
            }
            return false;
        }
        let failed = asset_server
            .as_ref()
            .is_some_and(|server| server.load_state(&*handle).is_failed());
        if failed {
            warn!("Sprite '{name}' is missing and will not be drawn");
        }
        !failed
    });
    if pending.is_empty() {
        info!("{} sprites loaded", loaded.len());
    }
}
