//! What an actor looks like, which sprite sheet shows it, and which frame of it.

use crate::catalog::{self, kind, mount_id, skin_id, slot};

/// Set on entries that are worn; the server sends no others.
pub const ENTRY_EQUIPPED: u16 = 1;

pub const MAX_ENTRIES: usize = 8;

/// One piece of gear on an actor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub slot: u16,
    pub item: u16,
    pub style: u16,
    pub flags: u16,
    /// The item in the world this entry stands for, or 0. Known to the server only.
    pub instance: u16,
}

/// The look of an actor as the server decides it and sends it to everyone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Appearance {
    pub contract_version: u16,
    pub profile: u16,
    pub skin: u16,
    /// Mount definition, 0 on foot.
    pub mount: u16,
    pub variation: u16,
    pub rig: u16,
    /// Raised with every change of the fields above or the entries.
    pub revision: u32,
    pub source_kind: u8,
    pub projection_kind: u8,
    pub subject_kind: u8,
    pub subject_key: [u8; 32],
    /// At most [`MAX_ENTRIES`], one per slot.
    pub entries: Vec<Entry>,
}

impl Appearance {
    /// Puts on the clothes of a profile, taking off all gear. Keeps counting the revision.
    pub fn apply_profile(&mut self, profile: &catalog::Profile) {
        *self = Self {
            contract_version: catalog::CONTRACT_VERSION,
            profile: profile.id,
            skin: profile.skin,
            revision: self.revision + 1,
            ..Self::default()
        };
    }

    pub fn entry(&self, slot: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.slot == slot)
    }

    /// Wears `entry`, replacing what was in its slot. False if there is no room.
    pub fn wear(&mut self, entry: Entry) -> bool {
        match self.entries.iter().position(|e| e.slot == entry.slot) {
            Some(i) if self.entries[i] == entry => return true,
            Some(i) => self.entries[i] = entry,
            None if self.entries.len() == MAX_ENTRIES => return false,
            None => self.entries.push(entry),
        }
        self.revision += 1;
        true
    }

    /// Takes off whatever is in `slot`.
    pub fn take_off(&mut self, slot: u16) -> Option<Entry> {
        let index = self.entries.iter().position(|e| e.slot == slot)?;
        self.revision += 1;
        Some(self.entries.remove(index))
    }

    /// Sits on the mount with this definition, or gets off with 0.
    pub fn set_mount(&mut self, mount: u16) {
        if self.mount != mount {
            self.mount = mount;
            self.rig = catalog::rig_for_mount(mount);
            self.revision += 1;
        }
    }

    pub fn weapon(&self) -> Option<&'static catalog::Item> {
        self.entries
            .iter()
            .find(|e| e.slot == slot::WEAPON && e.flags & ENTRY_EQUIPPED != 0)
            .and_then(|e| catalog::item(e.item))
    }

    /// The kind shown while swinging. Unarmed actors and crossbows have no picture of their own.
    pub fn swing_kind(&self) -> u16 {
        self.weapon().map_or(kind::IDLE_WALK, |w| w.swing_kind)
    }

    pub fn swing_ticks(&self) -> u32 {
        self.weapon()
            .map(|w| u32::from(w.swing_ticks))
            .filter(|&ticks| ticks > 0)
            .unwrap_or(catalog::DEFAULT_SWING_TICKS)
    }

    /// The sheet and playback for this look, or `None` for a combination nobody has drawn.
    pub fn look(&self, presentation_kind: u16) -> Option<Look> {
        if self.variation != 0 || self.rig != u16::from(self.mount != 0) {
            return None;
        }
        // Gear as the sheet names count it: armor, helmet, shield, weapon.
        let mut gear = [0_u8; 4];
        for entry in &self.entries {
            use catalog::item_id::*;
            let (digit, value) = match (entry.slot, entry.item) {
                (slot::BODY | slot::MOUNT, _) => continue,
                (slot::ARMOR, ARMOUR) => (0, 1),
                (slot::HEAD, HELMET) => (1, 1),
                (slot::SHIELD, SHIELD) => (2, 1),
                (slot::WEAPON, SWORD) => (3, 1),
                (slot::WEAPON, CROSSBOW) => (3, 2),
                _ => return None,
            };
            if entry.style != catalog::STYLE_DEFAULT {
                return None;
            }
            gear[digit] = value;
        }
        let sheet = if self.skin == skin_id::ADVENTURER {
            adventurer_sheet(self.mount, presentation_kind, gear)?
        } else if self.mount == 0 && gear == [0; 4] {
            Sheet::Plain(fixed_sheet(self.skin, presentation_kind)?)
        } else {
            return None;
        };
        let playback = match (presentation_kind, sheet) {
            (kind::DEATH, _) => Playback::ReverseClamp,
            (kind::ATTACK, Sheet::BeeSwordAttack { .. }) => Playback::Loop,
            (kind::ATTACK, _) => Playback::Clamp,
            _ => Playback::Loop,
        };
        Some(Look {
            sheet,
            playback,
            walks: presentation_kind == kind::IDLE_WALK,
        })
    }
}

fn adventurer_sheet(mount: u16, presentation_kind: u16, gear: [u8; 4]) -> Option<Sheet> {
    let [armor, helmet, shield, weapon] = gear;
    let (idle, attack) = match mount {
        0 => ("player", "attack"),
        mount_id::WOLF => ("wolfie", "wolack"),
        mount_id::BEE => ("bigbee", ""),
        _ => return None,
    };
    let family = match (presentation_kind, weapon) {
        (kind::IDLE_WALK, _) | (kind::ATTACK, 0) => idle,
        (kind::ATTACK, 1) if mount == mount_id::BEE => {
            return Some(Sheet::BeeSwordAttack {
                armor,
                helmet,
                shield,
            });
        }
        (kind::ATTACK, 1) => attack,
        (kind::DEATH, _) => "plydie",
        _ => return None,
    };
    Some(Sheet::Gear { family, gear })
}

fn fixed_sheet(skin: u16, presentation_kind: u16) -> Option<&'static str> {
    let (body, death) = match skin {
        skin_id::WALLACE => ("2026-08-12-030327-wallace", "2026-08-12-030327-wallace"),
        skin_id::GROMIT if presentation_kind == kind::IDLE_WALK => ("2026-08-12-030327-gromit", ""),
        skin_id::GRANDMA => ("2026-10-08-grandma-body", "2026-10-08-grandma-plydie"),
        skin_id::DRACULA => ("2026-10-08-dracula-body", "2026-10-08-dracula-plydie"),
        skin_id::WITCH => ("2026-10-08-witch-body", "2026-10-08-witch-plydie"),
        _ => return None,
    };
    match presentation_kind {
        kind::IDLE_WALK | kind::ATTACK => Some(body),
        kind::DEATH => Some(death),
        _ => None,
    }
}

/// Where the cells of a look come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    /// The file with this stem.
    Plain(&'static str),
    /// The file `family-AHSW`: armor, helmet, shield, weapon.
    Gear { family: &'static str, gear: [u8; 4] },
    /// The bee sheet with only the swoosh of the attack sheet pasted over it.
    BeeSwordAttack { armor: u8, helmet: u8, shield: u8 },
}

impl Sheet {
    /// The file holding the sheet; for the composite, the bee it starts from.
    pub fn stem(&self) -> String {
        match *self {
            Sheet::Plain(stem) => stem.to_string(),
            Sheet::Gear {
                family,
                gear: [a, h, s, w],
            } => format!("{family}-{a}{h}{s}{w}"),
            Sheet::BeeSwordAttack {
                armor,
                helmet,
                shield,
            } => format!("bigbee-{armor}{helmet}{shield}1"),
        }
    }
}

/// How the frame follows from the ticks since the presentation started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Loop,
    /// Holds the last frame.
    Clamp,
    /// Runs backward and holds the first frame.
    ReverseClamp,
}

impl Playback {
    pub fn frame(self, elapsed: u32, len: u32) -> u32 {
        match self {
            _ if len == 0 => 0,
            Playback::Loop => elapsed % len,
            Playback::Clamp => elapsed.min(len - 1),
            Playback::ReverseClamp => (len - 1).saturating_sub(elapsed),
        }
    }
}

/// A sheet and how to play it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub sheet: Sheet,
    pub playback: Playback,
    walks: bool,
}

impl Look {
    /// The animation of the sheet for a state of motion: walking is always the second one.
    pub fn animation(&self, locomotion: Locomotion) -> usize {
        let moving = matches!(locomotion, Locomotion::Moving | Locomotion::Airborne);
        usize::from(self.walks && moving)
    }
}

/// Alive or dead, as sent in snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Life {
    #[default]
    None = 0,
    Alive = 1,
    Dead = 2,
}

/// State of motion, as sent in snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Locomotion {
    #[default]
    None = 0,
    Idle = 1,
    Moving = 2,
    Airborne = 3,
}

impl Locomotion {
    /// `vel` in world units per second. Riders are never airborne.
    pub fn of_player(dead: bool, mounted: bool, grounded: bool, vel: [f32; 3]) -> Self {
        if !dead && !mounted && !grounded && vel[2] < -64.0 {
            Self::Airborne
        } else {
            Self::of_npc(dead, vel)
        }
    }

    pub fn of_npc(dead: bool, vel: [f32; 3]) -> Self {
        if dead {
            Self::None
        } else if vel[0] * vel[0] + vel[1] * vel[1] > 4.0 {
            Self::Moving
        } else {
            Self::Idle
        }
    }
}

/// Swinging or not, as sent in snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Combat {
    #[default]
    None = 0,
    Attacking = 1,
}

/// What an actor is seen doing and since when.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presentation {
    /// One of [`catalog::kind`]; 0 shows nothing.
    pub kind: u16,
    pub started_tick: u32,
    pub locomotion: Locomotion,
}

impl Presentation {
    /// Switches to the kind for this state. The clock restarts only when the kind changes.
    pub fn update(&mut self, appearance: &Appearance, life: Life, combat: Combat, tick: u32) {
        let kind = match (life, combat) {
            (Life::Dead, _) => kind::DEATH,
            (_, Combat::Attacking) => appearance.swing_kind(),
            _ => kind::IDLE_WALK,
        };
        if self.kind != kind {
            self.kind = kind;
            self.started_tick = tick;
        }
    }

    /// A new swing during a running attack plays it from the start.
    pub fn restart_attack(&mut self, swing_kind: u16, tick: u32) {
        if swing_kind == kind::ATTACK && self.kind == kind::ATTACK {
            self.started_tick = tick;
        }
    }

    pub fn elapsed(&self, tick: u32) -> u32 {
        tick.saturating_sub(self.started_tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{item_id, profile_id};

    fn adventurer(gear: &[(u16, u16)]) -> Appearance {
        let mut appearance = Appearance::default();
        appearance.apply_profile(catalog::profile(profile_id::ADVENTURER).unwrap());
        for &(slot, item) in gear {
            assert!(appearance.wear(Entry {
                slot,
                item,
                style: catalog::STYLE_DEFAULT,
                flags: ENTRY_EQUIPPED,
                instance: 0,
            }));
        }
        appearance
    }

    #[test]
    fn revision_counts_changes_only() {
        let mut look = adventurer(&[(slot::WEAPON, item_id::SWORD)]);
        let revision = look.revision;
        let sword = *look.entry(slot::WEAPON).unwrap();
        assert!(look.wear(sword));
        look.set_mount(0);
        assert_eq!(look.take_off(slot::HEAD), None);
        assert_eq!(look.revision, revision);
        look.set_mount(mount_id::WOLF);
        assert_eq!(look.take_off(slot::WEAPON), Some(sword));
        assert_eq!(look.revision, revision + 2);
        assert_eq!(look.rig, catalog::RIG_RIDER);
    }

    #[test]
    fn gear_picks_the_sheet() {
        let mut look = adventurer(&[
            (slot::ARMOR, item_id::ARMOUR),
            (slot::WEAPON, item_id::SWORD),
        ]);
        let stem = |look: &Appearance, kind| look.look(kind).map(|l| l.sheet.stem());
        assert_eq!(stem(&look, kind::IDLE_WALK).unwrap(), "player-1001");
        assert_eq!(stem(&look, kind::ATTACK).unwrap(), "attack-1001");
        assert_eq!(stem(&look, kind::DEATH).unwrap(), "plydie-1001");
        look.set_mount(mount_id::BEE);
        let attack = look.look(kind::ATTACK).unwrap();
        assert_eq!(attack.playback, Playback::Loop);
        assert!(matches!(
            attack.sheet,
            Sheet::BeeSwordAttack { armor: 1, .. }
        ));
        // A slot nobody has drawn yet.
        look.wear(Entry {
            slot: 200,
            ..Entry::default()
        });
        assert_eq!(look.look(kind::IDLE_WALK), None);
    }

    #[test]
    fn playback_ends_where_it_should() {
        let frames = |p: Playback| (0..5).map(|t| p.frame(t, 3)).collect::<Vec<_>>();
        assert_eq!(frames(Playback::Loop), [0, 1, 2, 0, 1]);
        assert_eq!(frames(Playback::Clamp), [0, 1, 2, 2, 2]);
        assert_eq!(frames(Playback::ReverseClamp), [2, 1, 0, 0, 0]);
    }

    #[test]
    fn presentation_restarts_only_when_it_changes() {
        let look = adventurer(&[(slot::WEAPON, item_id::SWORD)]);
        let mut shown = Presentation::default();
        shown.update(&look, Life::Alive, Combat::None, 5);
        shown.update(&look, Life::Alive, Combat::None, 9);
        assert_eq!((shown.kind, shown.started_tick), (kind::IDLE_WALK, 5));
        shown.update(&look, Life::Alive, Combat::Attacking, 10);
        shown.restart_attack(kind::ATTACK, 14);
        assert_eq!((shown.kind, shown.elapsed(20)), (kind::ATTACK, 6));
        shown.update(&look, Life::Dead, Combat::Attacking, 15);
        assert_eq!((shown.kind, shown.started_tick), (kind::DEATH, 15));
    }
}
