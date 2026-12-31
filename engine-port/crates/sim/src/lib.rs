//! The game without a window: rules, movement, appearance and the network protocol.
//!
//! Nothing here depends on Bevy, so the game, a dedicated server and the tests share it.

pub mod a3d;
pub mod appearance;
pub mod catalog;
pub mod client;
pub mod creatures;
pub mod map_data;
pub mod movement;
pub mod projectiles;
pub mod protocol;
pub mod rapture;
pub mod server;
pub mod skins;
pub mod structures;
pub mod terrain_diagonals;
pub mod transport;
