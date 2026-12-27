//! What the interface shows, as plain data. The client session fills these resources;
//! the widgets only read them.
//!
//! Names and texts are CP437. Positions are those of the camera: heights are raw.

use std::time::Duration;

use bevy::prelude::*;

/// The player of this client.
#[derive(Resource, Debug, Clone)]
pub struct LocalVitals {
    pub name: Vec<u8>,
    pub hp: i32,
    pub max_hp: i32,
    pub pos: [f32; 3],
    /// Facing in degrees: 0 = south, 90 = east.
    pub dir: f32,
    /// Yaw of the camera in degrees.
    pub yaw: f32,
    /// Name of the sprite in the `SpriteRegistry`, for the height of the name label.
    pub sprite: String,
}

impl Default for LocalVitals {
    fn default() -> Self {
        Self {
            name: b"player".to_vec(),
            hp: 100,
            max_hp: 100,
            pos: [0.0; 3],
            dir: 0.0,
            yaw: 0.0,
            sprite: String::new(),
        }
    }
}

/// Everybody else, in the order of the server.
#[derive(Resource, Debug, Clone, Default)]
pub struct RemoteActors(pub Vec<RemoteActor>);

#[derive(Debug, Clone)]
pub struct RemoteActor {
    pub kind: ActorKind,
    pub name: Vec<u8>,
    pub pos: [f32; 3],
    pub is_alive: bool,
    /// Delay to the server, if it is known.
    pub lag_ms: Option<u32>,
    /// As in [`LocalVitals`].
    pub sprite: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    Player,
    /// A creature that attacks players.
    Enemy,
    /// Any other creature.
    Creature,
}

/// The items of the local player, in the order of the server.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct OwnedItems(pub Vec<OwnedItem>);

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedItem {
    pub id: u16,
    /// Short name from the catalog, `UNMAPPED` or `UNKNOWN`.
    pub label: String,
    pub is_equipped: bool,
    pub is_mount: bool,
    /// Name of the picture in the `SpriteRegistry`.
    pub sprite: String,
}

/// The items within reach, nearest first.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct PickupItems(pub Vec<PickupItem>);

#[derive(Debug, Clone, PartialEq)]
pub struct PickupItem {
    pub id: u16,
    /// A block that stands. Its picture is the same as that of one from a pile.
    pub is_placed: bool,
    /// Name of the picture in the `SpriteRegistry`.
    pub sprite: String,
}

/// What characters said lately. Whoever draws it removes what is over.
#[derive(Resource, Debug, Clone, Default)]
pub struct SpeechFeed(pub Vec<Speech>);

#[derive(Debug, Clone)]
pub struct Speech {
    pub speaker: Vec<u8>,
    pub text: Vec<u8>,
    /// Where the speaker stood.
    pub pos: [f32; 3],
    /// `Time::elapsed` when it was said.
    pub said_at: Duration,
}

/// Hits to show as rising numbers. The HUD removes them after a second.
#[derive(Resource, Debug, Clone, Default)]
pub struct DamageNumbers(pub Vec<DamageNumber>);

#[derive(Debug, Clone)]
pub struct DamageNumber {
    pub amount: i32,
    pub pos: [f32; 3],
    /// `Time::elapsed` when it was dealt.
    pub dealt_at: Duration,
}

/// The connection to the server.
#[derive(Resource, Debug, Clone, Default)]
pub struct ConnectionState {
    pub is_online: bool,
    pub lag_ms: u32,
    pub max_players: u32,
    /// Shows the reconnecting screen instead of the world.
    pub is_reconnecting: bool,
}

/// Places on the minimap, in the order of the map file.
#[derive(Resource, Debug, Clone, Default)]
pub struct MapMarkers(pub Vec<MapMarker>);

#[derive(Debug, Clone, Default)]
pub struct MapMarker {
    pub name: Vec<u8>,
    pub label: Vec<u8>,
    pub pos: [f32; 2],
    pub fg: u8,
    pub glyph: u8,
    /// 1 = building.
    pub kind: u8,
}
