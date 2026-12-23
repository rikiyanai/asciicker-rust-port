//! The game without a window: rules, movement, appearance and the network protocol.
//!
//! Nothing here depends on Bevy, so the game, a dedicated server and the tests share it.

pub mod client;
pub mod protocol;
pub mod transport;
