//! Items and mounts, and the ids of what the rules know by name. The skins are in [`crate::skins`],
//! what players build with is in `structures.json`, and animals to ride are in `creatures.json`.

use std::sync::LazyLock;

use crate::creatures::CREATURES;
pub use crate::structures::{
    CUBE, Drawing, Material, Part, STRUCTURES, Side, Structure, StyleDrawing, structure,
};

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
    // The appearance bundle has 603 for items in the world and 604 for those in the inventory.
    /// [`IDLE_WALK`] on skis: gliding or pushing.
    pub const SKI: u16 = 605;
    /// [`ATTACK`] on skis.
    pub const SKI_ATTACK: u16 = 606;
}

pub const STYLE_DEFAULT: u16 = 500;
/// Blocks on the Moon. The appearance bundle of the Y92 repository uses the ids up to 511.
pub const STYLE_CHEESE: u16 = 512;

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
    pub const SKIS: u16 = 418;
    pub const WITCH_HAT: u16 = 440;
    pub const WAND: u16 = 441;
    pub const BROOM: u16 = 442;
    pub const BLOCK: u16 = 420;
    pub const TALL_BLOCK: u16 = 421;
    pub const STEPS: u16 = 422;
    pub const PILLAR: u16 = 423;
}

pub mod mount_id {
    pub const WOLF: u16 = 950;
    pub const BEE: u16 = 951;
    pub const BROOM: u16 = 972;
}

/// Profiles with a part of their own in the game.
pub mod profile_id {
    /// That of the enemies.
    pub const ADVENTURER: u16 = 200;
    /// The companion of every player.
    pub const GROMIT: u16 = 202;
    pub const COOKER: u16 = 206;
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

#[derive(Clone, Debug)]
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
    /// Its other looks, as `world_visuals` and `inventory_visuals` in the appearance bundle.
    pub styles: &'static [ItemStyle],
}

/// How an item looks in one style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemStyle {
    pub id: u16,
    /// As [`Item::sprite`].
    pub sprite: &'static str,
    /// As [`Block::mesh`], for items that can be placed.
    pub mesh: Option<&'static str>,
}

impl Item {
    /// The sheet and the mesh in a style. Without a look for it, those of the plain one.
    pub fn look(&self, style: u16) -> ItemStyle {
        let own = self.styles.iter().find(|look| look.id == style);
        own.copied().unwrap_or(ItemStyle {
            id: STYLE_DEFAULT,
            sprite: self.sprite,
            mesh: self.block.as_ref().map(|block| block.mesh),
        })
    }

    /// The plain look and all others.
    pub fn looks(&self) -> impl Iterator<Item = ItemStyle> {
        [self.look(STYLE_DEFAULT)]
            .into_iter()
            .chain(self.styles.iter().copied())
    }
}

/// An item that can be placed in the world as a solid thing. Placeable items are only picked up
/// on request.
#[derive(Clone, Debug)]
pub struct Block {
    pub durability: u16,
    pub place_distance: f32,
    pub half_width: f32,
    pub height: f32,
    /// What the mesh looks like and what blocks the way.
    pub parts: &'static [Part],
    /// Whether it turns with the one who places it.
    pub is_directed: bool,
    /// Whether it lies on whatever is below any part of it, beside others of its kind. Other blocks
    /// need something below their middle to stand on.
    pub is_deck: bool,
    /// Up to which raw height above their feet players can put it on something.
    pub reach: f32,
    /// Mesh in `assets/meshes`, without extension.
    pub mesh: &'static str,
}

pub const DEFAULT_SWING_TICKS: u32 = 8;

/// Gear, mounts, the structures and then the creatures, by id.
pub static ITEMS: LazyLock<Vec<Item>> = LazyLock::new(|| {
    let structures = STRUCTURES.iter().map(|structure| structure.item.clone());
    let creatures = CREATURES.iter().map(|creature| creature.item.clone());
    let gear = GEAR.iter().cloned();
    let mut items: Vec<_> = gear.chain(structures).chain(creatures).collect();
    items.sort_by_key(|item| item.id);
    items
});

static GEAR: [Item; 11] = [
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
    Item {
        usage: ItemUse::Loot,
        ..wearable(item_id::SKIS, 0, "skis", "item-skis")
    },
    wearable(
        item_id::WITCH_HAT,
        slot::HEAD,
        "witch_hat",
        "item-witch-hat",
    ),
    Item {
        usage: ItemUse::Weapon,
        swing_kind: kind::ATTACK,
        swing_ticks: 12,
        swing_range: 14.0,
        projectile_units_per_tick: 1.25,
        ..wearable(item_id::WAND, slot::WEAPON, "witch_wand", "item-witch-wand")
    },
    Item {
        usage: ItemUse::Mount,
        mount: mount_id::BROOM,
        ..wearable(
            item_id::BROOM,
            slot::MOUNT,
            "broom_mountable",
            "witch-broom",
        )
    },
];

pub(crate) const fn wearable(id: u16, slot: u16, slug: &'static str, sprite: &'static str) -> Item {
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
        styles: &[],
    }
}

pub fn item(id: u16) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.id == id)
}

#[derive(Debug)]
pub struct Mount {
    pub id: u16,
    /// Value of the mount field in snapshots and in the movement step: 1 for those that walk, such
    /// as the wolf, and 2 for the bee.
    pub state: u8,
    pub rig: u16,
}

pub static MOUNTS: LazyLock<Vec<Mount>> = LazyLock::new(|| {
    let mount = |id, state| Mount {
        id,
        state,
        rig: RIG_RIDER,
    };
    let creatures = CREATURES
        .iter()
        .map(|creature| mount(creature.item.mount, 1));
    let own = [
        mount(mount_id::WOLF, 1),
        mount(mount_id::BEE, 2),
        mount(mount_id::BROOM, 2),
    ];
    own.into_iter().chain(creatures).collect()
});

pub fn mount(id: u16) -> Option<&'static Mount> {
    MOUNTS.iter().find(|m| m.id == id)
}

/// The rig of a rider on `mount_id`, or [`RIG_NONE`] on foot and for unknown mounts.
pub fn rig_for_mount(mount_id: u16) -> u16 {
    mount(mount_id).map_or(RIG_NONE, |m| m.rig)
}
