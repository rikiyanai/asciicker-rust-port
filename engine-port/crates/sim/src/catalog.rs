//! Items and mounts, and the ids of what the rules know by name. The skins are in [`crate::skins`].

/// Slots of an appearance entry and of an equipped item.
pub mod slot {
    pub const BODY: u16 = 300;
    pub const HEAD: u16 = 301;
    pub const SHIELD: u16 = 302;
    pub const WEAPON: u16 = 303;
    pub const ARMOR: u16 = 306;
    pub const MOUNT: u16 = 307;
    pub const HELD: u16 = 308;
}

/// What an actor is seen doing.
pub mod kind {
    pub const IDLE_WALK: u16 = 600;
    pub const ATTACK: u16 = 601;
    pub const DEATH: u16 = 602;
}

pub const STYLE_DEFAULT: u16 = 500;

pub const RIG_NONE: u16 = 0;
pub const RIG_RIDER: u16 = 1;

pub mod item_id {
    pub const SHIELD: u16 = 402;
    pub const SWORD: u16 = 409;
    pub const HELMET: u16 = 410;
    pub const ARMOUR: u16 = 411;
    pub const WOLF: u16 = 412;
    pub const BEE: u16 = 413;
    pub const CROSSBOW: u16 = 417;
    pub const BLOCK: u16 = 420;
    pub const TALL_BLOCK: u16 = 421;
    pub const STEPS: u16 = 422;
    pub const PILLAR: u16 = 423;
}

pub mod mount_id {
    pub const WOLF: u16 = 950;
    pub const BEE: u16 = 951;
}

/// Profiles with a part of their own in the game.
pub mod profile_id {
    /// That of the enemies.
    pub const ADVENTURER: u16 = 200;
    /// The companion of every player.
    pub const GROMIT: u16 = 202;
}

/// Version of the ids above, sent in the join request and with every appearance.
pub const CONTRACT_VERSION: u16 = 2;

/// What an item is for. The values travel over the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ItemUse {
    Weapon = 1,
    Consumable = 2,
    Loot = 3,
    Wearable = 4,
    Mount = 5,
    Block = 6,
}

#[derive(Debug)]
pub struct Item {
    pub id: u16,
    pub slot: u16,
    pub mount: u16,
    pub usage: ItemUse,
    pub slug: &'static str,
    /// Sheet in `assets/sprites`, without extension, for the world and the inventory.
    pub sprite: &'static str,
    /// Presentation kind of a swing with this weapon; 0 for other items.
    pub swing_kind: u16,
    /// How long that kind is shown; 0 means [`DEFAULT_SWING_TICKS`].
    pub swing_ticks: u8,
    /// 0 means the general melee range.
    pub swing_range: f32,
    /// 0 for weapons that shoot nothing.
    pub projectile_units_per_tick: f32,
    /// Power against blocks, or the power needed to break this block.
    pub break_power: u8,
    pub block: Option<Block>,
}

/// The lowest and the highest corner of a part of a block, which reaches from -1 to 1 across and
/// from 0 to 1 up.
pub type Part = [[f32; 3]; 2];

pub const CUBE: &[Part] = &[[[-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]]];
/// Four treads that rise to the south.
const STEPS: &[Part] = &[
    [[-1.0, 0.5, 0.0], [1.0, 1.0, 0.25]],
    [[-1.0, 0.0, 0.0], [1.0, 0.5, 0.5]],
    [[-1.0, -0.5, 0.0], [1.0, 0.0, 0.75]],
    [[-1.0, -1.0, 0.0], [1.0, -0.5, 1.0]],
];
/// A shaft with a wider top. Characters fit below the top.
const PILLAR: &[Part] = &[
    [[-0.5, -0.5, 0.0], [0.5, 0.5, 0.875]],
    [[-1.0, -1.0, 0.875], [1.0, 1.0, 1.0]],
];

/// An item that can be placed in the world as a solid thing. Placeable items are only picked up
/// on request.
#[derive(Debug)]
pub struct Block {
    pub durability: u16,
    pub place_distance: f32,
    pub half_width: f32,
    pub height: f32,
    /// What the mesh looks like and what blocks the way.
    pub parts: &'static [Part],
    /// Whether it turns with the one who places it.
    pub is_directed: bool,
    /// Mesh in `assets/meshes`, without extension.
    pub mesh: &'static str,
}

pub const DEFAULT_SWING_TICKS: u32 = 8;

/// The last two are additions of this port.
pub static ITEMS: [Item; 11] = [
    wearable(item_id::SHIELD, slot::SHIELD, "shield_item", "item-shield"),
    Item {
        usage: ItemUse::Weapon,
        swing_kind: kind::ATTACK,
        swing_ticks: 12,
        break_power: 1,
        ..wearable(item_id::SWORD, slot::WEAPON, "normal_sword", "item-sword")
    },
    wearable(item_id::HELMET, slot::HEAD, "normal_helmet", "item-helmet"),
    wearable(item_id::ARMOUR, slot::ARMOR, "normal_armour", "item-armor"),
    Item {
        usage: ItemUse::Mount,
        mount: mount_id::WOLF,
        ..wearable(item_id::WOLF, slot::MOUNT, "wolf_mountable", "wolfie")
    },
    Item {
        usage: ItemUse::Mount,
        mount: mount_id::BEE,
        ..wearable(item_id::BEE, slot::MOUNT, "bee_mountable", "bigbee")
    },
    Item {
        usage: ItemUse::Weapon,
        swing_kind: kind::IDLE_WALK,
        swing_range: 14.0,
        projectile_units_per_tick: 1.25,
        ..wearable(
            item_id::CROSSBOW,
            slot::WEAPON,
            "weapon_crossbow",
            "item-crossbow",
        )
    },
    block(item_id::BLOCK, "legacy_yy_block", 16.0),
    block(item_id::TALL_BLOCK, "tall_yy_block", 40.0),
    Item {
        sprite: "yy-steps-angles",
        block: Some(Block {
            parts: STEPS,
            is_directed: true,
            mesh: "yy_steps_mesh",
            ..cube(40.0)
        }),
        ..block(item_id::STEPS, "yy_steps", 40.0)
    },
    Item {
        sprite: "yy-pillar-angles",
        block: Some(Block {
            half_width: 2.0,
            parts: PILLAR,
            mesh: "yy_pillar_mesh",
            ..cube(120.0)
        }),
        ..block(item_id::PILLAR, "yy_pillar", 120.0)
    },
];

const fn wearable(id: u16, slot: u16, slug: &'static str, sprite: &'static str) -> Item {
    Item {
        id,
        slot,
        mount: 0,
        usage: ItemUse::Wearable,
        slug,
        sprite,
        swing_kind: 0,
        swing_ticks: 0,
        swing_range: 0.0,
        projectile_units_per_tick: 0.0,
        break_power: 0,
        block: None,
    }
}

const fn block(id: u16, slug: &'static str, height: f32) -> Item {
    Item {
        usage: ItemUse::Block,
        break_power: 1,
        block: Some(cube(height)),
        ..wearable(id, slot::HELD, slug, "legacy-yy-block-angles")
    }
}

const fn cube(height: f32) -> Block {
    Block {
        durability: 3,
        place_distance: 4.0,
        half_width: 4.0,
        height,
        parts: CUBE,
        is_directed: false,
        mesh: "legacy_yy_block_mesh",
    }
}

pub fn item(id: u16) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.id == id)
}

#[derive(Debug)]
pub struct Mount {
    pub id: u16,
    /// Value of the mount field in snapshots and in the movement step: 1 wolf, 2 bee.
    pub state: u8,
    pub rig: u16,
}

pub static MOUNTS: [Mount; 2] = [
    Mount {
        id: mount_id::WOLF,
        state: 1,
        rig: RIG_RIDER,
    },
    Mount {
        id: mount_id::BEE,
        state: 2,
        rig: RIG_RIDER,
    },
];

pub fn mount(id: u16) -> Option<&'static Mount> {
    MOUNTS.iter().find(|m| m.id == id)
}

/// The rig of a rider on `mount_id`, or [`RIG_NONE`] on foot and for unknown mounts.
pub fn rig_for_mount(mount_id: u16) -> u16 {
    mount(mount_id).map_or(RIG_NONE, |m| m.rig)
}
