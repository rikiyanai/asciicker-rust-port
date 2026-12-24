//! Every id the server hands out: profiles, skins, items, mounts, and what they mean.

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

pub mod profile_id {
    pub const ADVENTURER: u16 = 200;
    pub const WALLACE: u16 = 201;
    pub const GROMIT: u16 = 202;
    pub const GRANDMA: u16 = 203;
    pub const DRACULA: u16 = 204;
    pub const WITCH: u16 = 205;
}

pub mod skin_id {
    pub const ADVENTURER: u16 = 101;
    pub const WALLACE: u16 = 102;
    pub const GROMIT: u16 = 103;
    pub const GRANDMA: u16 = 104;
    pub const DRACULA: u16 = 105;
    pub const WITCH: u16 = 106;
}

/// Version of the ids above, sent in the join request and with every appearance.
pub const CONTRACT_VERSION: u16 = 2;

/// Which combinations of gear a profile has pictures for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileKind {
    /// All gear and mounts.
    FullPlayer,
    /// A single sheet: no gear, no mount.
    FixedPlayer,
    /// A single sheet that only idles and walks.
    Companion,
}

#[derive(Debug)]
pub struct Profile {
    pub id: u16,
    pub skin: u16,
    pub slug: &'static str,
    pub kind: ProfileKind,
}

pub static PROFILES: [Profile; 6] = {
    use ProfileKind::*;
    const fn profile(id: u16, skin: u16, slug: &'static str, kind: ProfileKind) -> Profile {
        Profile {
            id,
            skin,
            slug,
            kind,
        }
    }
    [
        profile(
            profile_id::ADVENTURER,
            skin_id::ADVENTURER,
            "default_profile",
            FullPlayer,
        ),
        profile(
            profile_id::WALLACE,
            skin_id::WALLACE,
            "wallace_player",
            FixedPlayer,
        ),
        profile(
            profile_id::GROMIT,
            skin_id::GROMIT,
            "gromit_companion",
            Companion,
        ),
        profile(
            profile_id::GRANDMA,
            skin_id::GRANDMA,
            "grandma_player",
            FixedPlayer,
        ),
        profile(
            profile_id::DRACULA,
            skin_id::DRACULA,
            "dracula_player",
            FixedPlayer,
        ),
        profile(
            profile_id::WITCH,
            skin_id::WITCH,
            "witch_player",
            FixedPlayer,
        ),
    ]
};

pub fn profile(id: u16) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.id == id)
}

/// Whether actors of this profile may equip and mount. Id 0 is the default profile.
pub fn profile_allows_equipment(id: u16) -> bool {
    id == 0 || profile(id).is_some_and(|p| p.kind == ProfileKind::FullPlayer)
}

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

/// A skin that players can ask for by name.
#[derive(Debug, PartialEq, Eq)]
pub struct Skin {
    pub alias: &'static str,
    pub profile: u16,
}

/// In the order in which K steps through them. The first one is the default.
pub static SKINS: [Skin; 5] = [
    Skin {
        alias: "adventurer",
        profile: profile_id::ADVENTURER,
    },
    Skin {
        alias: "wallace",
        profile: profile_id::WALLACE,
    },
    Skin {
        alias: "grandma",
        profile: profile_id::GRANDMA,
    },
    Skin {
        alias: "dracula",
        profile: profile_id::DRACULA,
    },
    Skin {
        alias: "witch",
        profile: profile_id::WITCH,
    },
];

/// The skin called `alias`, ignoring case. Empty, `default` and unknown names give the default.
pub fn requested_skin(alias: &str) -> &'static Skin {
    SKINS
        .iter()
        .find(|s| s.alias.eq_ignore_ascii_case(alias))
        .unwrap_or(&SKINS[0])
}

/// The skin after `profile` in the cycle; the first one for profiles that nobody can choose.
pub fn next_skin(profile: u16) -> &'static Skin {
    let next = SKINS.iter().position(|s| s.profile == profile);
    &SKINS[next.map_or(0, |i| (i + 1) % SKINS.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skins_are_found_by_name_and_step_in_a_circle() {
        assert_eq!(requested_skin("WITCH").profile, profile_id::WITCH);
        for name in ["", "default", "gromit", "wallace "] {
            assert_eq!(requested_skin(name).alias, "adventurer", "{name:?}");
        }
        let mut seen = vec![SKINS[0].profile];
        while seen.len() < SKINS.len() {
            seen.push(next_skin(*seen.last().unwrap()).profile);
        }
        assert_eq!(seen, SKINS.each_ref().map(|s| s.profile));
        assert_eq!(next_skin(profile_id::WITCH).alias, "adventurer");
        assert_eq!(next_skin(profile_id::GROMIT).alias, "adventurer");
    }

    #[test]
    fn only_the_adventurer_uses_gear() {
        for p in &PROFILES {
            assert_eq!(
                profile_allows_equipment(p.id),
                p.id == profile_id::ADVENTURER
            );
        }
        assert!(profile_allows_equipment(0));
        assert!(!profile_allows_equipment(999));
    }
}
