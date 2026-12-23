//! Bevy loader for `.xp` files that are not part of a map.

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::tasks::ConditionalSendFuture;

use super::error::AssetError;
use super::xp_sprite::{XpSprite, parse_xp};

/// Bevy asset loader for `.xp` sprite files.
///
/// Reads gzip-compressed REXPaint sprite data and returns a typed
/// [`XpSprite`] asset accessible via `Handle<XpSprite>`.
#[derive(Default, bevy::reflect::TypePath)]
pub struct XpSpriteLoader;

impl AssetLoader for XpSpriteLoader {
    type Asset = XpSprite;
    type Settings = ();
    type Error = AssetError;

    fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> impl ConditionalSendFuture<Output = Result<Self::Asset, Self::Error>> {
        async {
            let mut bytes = Vec::new();
            reader
                .read_to_end(&mut bytes)
                .await
                .map_err(AssetError::Io)?;
            parse_xp(&bytes)
        }
    }

    fn extensions(&self) -> &[&str] {
        &["xp"]
    }
}
