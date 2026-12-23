//! The pictures of the interface itself. They are part of the program, so that they are
//! there from the first frame on. Pictures of items come from the `SpriteRegistry`.

use bevy::prelude::*;

use crate::asset_loader::xp_sprite::parse_xp;
use crate::render::sprite_atlas::SpriteAtlas;

#[derive(Resource)]
pub struct UiSprites {
    /// Frame of the inventory panel.
    pub inventory: SpriteAtlas,
    /// Buttons in the upper corners: 0 opens the inventory, 1 the menu.
    pub buttons: SpriteAtlas,
}

impl Default for UiSprites {
    fn default() -> Self {
        Self {
            inventory: load(include_bytes!("../../assets/sprites/inventory.xp")),
            buttons: load(include_bytes!("../../assets/sprites/character.xp")),
        }
    }
}

/// Load a sprite that is part of the program.
pub(super) fn load(xp: &[u8]) -> SpriteAtlas {
    let sprite = parse_xp(xp).and_then(|xp| SpriteAtlas::from_xp(&xp));
    sprite.expect("a sprite of the interface is broken")
}
