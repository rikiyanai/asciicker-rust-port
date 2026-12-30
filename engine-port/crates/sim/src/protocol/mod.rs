//! The wire protocol of the C++ runtime: one message per WebSocket frame, packed, little-endian.
//!
//! Two C++ products exist that cannot join each other. They differ in the contract hashes, in the
//! answer to a join and in the size of a snapshot entity; see [`WireLayout`].

mod client;
mod contract;
mod server;
mod snapshot;
mod wire;

pub use client::{ClientMessage, ItemAction, JoinRequest, LagProbe, MoveInput};
pub use contract::{Contract, RefuseReason, WireLayout, name_is_valid, normalize_name};
pub use server::{
    Appearance, AppearanceEntry, COLLISION_SAMPLES_PER_MESSAGE, CollisionDebug, CollisionSample,
    Curvature, Damage, Decal, ItemChange, Joined, LagAnswer, PlayerJoined, ServerMessage, Swing,
};
pub use snapshot::{S3Pose, Snapshot, SnapshotEntity};

/// No entity, no owner, or the world.
pub const NOBODY: u16 = 0xFFFF;
/// Player ids are 0 to 49.
pub const MAX_PLAYERS: usize = 50;
/// NPC ids are 50 plus their index.
pub const NPC_ID_BASE: u16 = 50;
/// Length of a server tick in microseconds.
pub const TICK_US: u64 = 33_333;
/// Longest chat text in bytes.
pub const MAX_TALK: usize = 255;

/// The same angle in degrees between -180 and 180; 0 if it is not a number.
pub fn wrap_degrees(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let angle = angle % 360.0;
    if angle > 180.0 {
        angle - 360.0
    } else if angle < -180.0 {
        angle + 360.0
    } else {
        angle
    }
}

pub mod life {
    pub const NONE: u8 = 0;
    pub const ALIVE: u8 = 1;
    pub const DEAD: u8 = 2;
}

pub mod mount {
    pub const NONE: u8 = 0;
    pub const WOLF: u8 = 1;
    pub const BEE: u8 = 2;
}

pub mod locomotion {
    pub const NONE: u8 = 0;
    pub const IDLE: u8 = 1;
    pub const MOVING: u8 = 2;
    pub const AIRBORNE: u8 = 3;
}

pub mod combat {
    pub const NONE: u8 = 0;
    pub const ATTACKING: u8 = 1;
}

/// Values of `presentation_kind`.
pub mod presentation {
    pub const IDLE_WALK: u16 = 600;
    pub const ATTACK: u16 = 601;
    pub const DEATH: u16 = 602;
    pub const SKI: u16 = 605;
    pub const SKI_ATTACK: u16 = 606;
}

/// Values of `SnapshotEntity::entity_type`. The numbers are swapped in [`appearance_type`].
pub mod snapshot_type {
    pub const NPC: u8 = 1;
    pub const PLAYER: u8 = 2;
}

/// Values of `Appearance::entity_type`. The numbers are swapped in [`snapshot_type`].
pub mod appearance_type {
    pub const PLAYER: u8 = 1;
    pub const NPC: u8 = 2;
}

/// Bits of `SnapshotEntity::state_flags`.
pub mod snapshot_state {
    pub const ALIVE: u8 = 1;
    /// The entity is no longer visible to the receiver; only in `q` messages.
    pub const REMOVE: u8 = 2;
    pub const GROUNDED: u8 = 4;
    pub const NPC_NEEDS_PHYSICS: u8 = 8;
}

/// Values of `SnapshotEntity::support_source`.
pub mod support_source {
    pub const NONE: u8 = 0;
    pub const TERRAIN: u8 = 1;
    pub const MESH: u8 = 2;
    pub const PLACED_BLOCK: u8 = 3;
    pub const WATER: u8 = 4;
}

/// Bits of `MoveInput::flags`.
pub mod move_flags {
    pub const JUMP: u8 = 1;
    pub const FLY: u8 = 2;
    pub const ATTACK: u8 = 4;
    pub const MOUNT_SHIFT: u8 = 3;
    pub const MOUNT_MASK: u8 = 0x18;
    /// The player is on skis.
    pub const SKI: u8 = 0x20;
}

/// Values of `ItemAction::kind`.
pub mod item_action {
    pub const PICKUP: u8 = 1;
    pub const DROP: u8 = 2;
    pub const USE: u8 = 3;
    pub const PLACE: u8 = 4;
}

/// Values of `ItemChange::kind`.
pub mod item_change {
    pub const PICKUP: u8 = 1;
    pub const DROP: u8 = 2;
    pub const CONSUME: u8 = 3;
    pub const OWNER_SET: u8 = 4;
    pub const OWNER_CLEAR: u8 = 5;
    pub const EQUIP_SET: u8 = 6;
    pub const EQUIP_CLEAR: u8 = 7;
    pub const RESPAWN_RESET: u8 = 8;
    pub const PLACE: u8 = 9;
    pub const REMOVE: u8 = 10;
}

/// Bits of `ItemChange::state_flags`.
pub mod item_state {
    pub const WORLD: u16 = 0x01;
    pub const EQUIPPED: u16 = 0x02;
    pub const MAP_AUTHORED: u16 = 0x04;
    pub const PLACED: u16 = 0x08;
    pub const COLLIDABLE: u16 = 0x10;
    pub const EXPLICIT_PICKUP_ONLY: u16 = 0x20;
    /// Quarter turns of a placed block that has a direction. An addition of this port, which
    /// C++ clients ignore.
    pub const TURN: u16 = 0xC0;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("empty message")]
    Empty,
    #[error("unknown message {0:#04x}")]
    UnknownToken(u8),
    #[error("message {token:?} cannot be {size} bytes long")]
    WrongSize { token: char, size: usize },
    #[error("snapshot layout {0} is not supported")]
    SnapshotLayout(u8),
}
