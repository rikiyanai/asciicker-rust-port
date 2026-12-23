//! System sets for cross-plugin ordering.
//!
//! Defines named sets for render pipeline and character systems so that
//! ordering constraints can be expressed without direct system references.

use bevy::prelude::*;

/// Render pipeline system sets.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum RenderSet {
    /// The main render pipeline system (PostUpdate).
    Pipeline,
    /// Water ripple time advancement (Update).
    /// R8-XP-002: Gated on GameState::Playing by GamePlugin to avoid
    /// unnecessary ripple_time advancement during MainMenu/Loading.
    WaterTime,
}

/// Run condition of the debug and tuning keys: Ctrl and the left Alt key are held. The
/// right one does not count, because with Ctrl it is AltGr, which types characters.
pub fn debug_keys_enabled(keys: Option<Res<ButtonInput<KeyCode>>>) -> bool {
    keys.is_some_and(|keys| {
        keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
            && keys.pressed(KeyCode::AltLeft)
    })
}

/// Character system sets.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum CharacterSet {
    /// PreUpdate: clear_sprite_queue, accumulate_player_input
    PreUpdateInput,
    /// PostUpdate: query_character_sprites
    SpritePush,
    /// PostUpdate: sync_physics_to_character (registered by GamePlugin, Phase 7)
    PhysicsSync,
}
