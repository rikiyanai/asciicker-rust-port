use bevy::prelude::*;

pub mod a3d_terrain;
pub mod a3d_world;
pub mod akm_mesh;
pub mod bevy_loaders;
pub mod constants;
pub mod error;
pub mod glyph_profile;
pub mod xp_sprite;

pub use error::AssetError;

use bevy_loaders::XpSpriteLoader;
use xp_sprite::PackedSprite;

pub struct AssetLoaderPlugin;

impl Plugin for AssetLoaderPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<PackedSprite>();
        app.register_asset_loader(XpSpriteLoader);
    }
}
