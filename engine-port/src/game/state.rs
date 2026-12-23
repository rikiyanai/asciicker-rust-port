//! What the game is doing as a whole.

use bevy::prelude::*;

/// The menus lead to `Loading`, which always begins a new game, and back to `Playing`.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum GameState {
    /// The main menu covers everything. A game may go on behind it.
    #[default]
    MainMenu,
    /// The map is read and the server lets the player in. See `session`.
    Loading,
    Playing,
}
