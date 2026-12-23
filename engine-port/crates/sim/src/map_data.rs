//! What the server needs from a map file beside the terrain and the meshes.
//!
//! The asset loader fills these structs; the server only reads them.

/// Everything of a map that lives on the server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapData {
    /// In the order in which the C++ runtime visits the items of a world. The order decides
    /// their ids and which ones are left out when there are more than 256.
    pub items: Vec<MapItem>,
    /// In file order. The server goes through them backwards, as the C++ runtime does.
    pub enemy_generators: Vec<EnemyGenerator>,
    /// Only maps of version 4 and later have one.
    pub player_start: Option<PlayerStart>,
}

/// An item that lies in the world when the game begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapItem {
    /// Id in the item catalog (402 shield, 409 sword, ...). The loader translates the item
    /// numbers of old maps; items without a counterpart in the catalog are left out there or,
    /// if they get here, skipped by the server.
    pub definition: u16,
    /// 0 means the default style (500).
    pub style: u16,
    /// The server puts the item on the terrain; the height counts only where there is none.
    pub pos: [f32; 3],
    /// Becomes the id of the item if it is between 1 and 65535 and not taken. -1 for none.
    pub story_id: i32,
}

/// A place where enemies appear, 44 bytes in the map file.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EnemyGenerator {
    pub pos: [f32; 3],
    /// Number of enemies.
    pub alive_max: i32,
    /// Two to the power of this is the shortest and the longest time to come back in seconds.
    pub revive_min: i32,
    pub revive_max: i32,
    /// Chance in elevenths.
    pub armor: i32,
    pub helmet: i32,
    /// In the file, but never used.
    pub shield: i32,
    /// Weights of the two weapons. Both 0: unarmed.
    pub sword: i32,
    pub crossbow: i32,
}

/// Where players appear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerStart {
    /// The server puts players on the terrain; the height counts only where there is none.
    pub pos: [f32; 3],
    /// View and body direction in degrees. For the camera of the client; the server does not use them.
    pub yaw: f32,
    pub dir: f32,
}
