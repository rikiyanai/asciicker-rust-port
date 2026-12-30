//! What an actor looks like, and which frame of its sheet is seen.

use crate::catalog::{self, kind, slot};
use crate::skins::{Sheet, Skin};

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

impl Entry {
    /// An item in its plain style, worn.
    pub fn worn(item: &catalog::Item) -> Self {
        Self {
            slot: item.slot,
            item: item.id,
            style: catalog::STYLE_DEFAULT,
            flags: ENTRY_EQUIPPED,
            instance: 0,
        }
    }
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
    pub fn apply_profile(&mut self, skin: &Skin) {
        *self = Self {
            contract_version: catalog::CONTRACT_VERSION,
            profile: skin.profile,
            skin: skin.id,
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
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub sheet: Sheet<'a>,
    pub playback: Playback,
    pub(crate) walks: bool,
}

impl Look<'_> {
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
    /// The same kind on skis.
    pub fn on_skis(kind: u16) -> u16 {
        match kind {
            kind::IDLE_WALK => kind::SKI,
            kind::ATTACK => kind::SKI_ATTACK,
            other => other,
        }
    }

    /// Switches to the kind for this state. The clock restarts only when the kind changes, and
    /// not when somebody steps on or off skis during a swing.
    pub fn update(
        &mut self,
        appearance: &Appearance,
        life: Life,
        combat: Combat,
        on_skis: bool,
        tick: u32,
    ) {
        let kind = match (life, combat) {
            (Life::Dead, _) => kind::DEATH,
            (_, Combat::Attacking) => appearance.swing_kind(),
            _ => kind::IDLE_WALK,
        };
        let kind = if on_skis { Self::on_skis(kind) } else { kind };
        let is_same_swing = Self::is_swing(self.kind) && Self::is_swing(kind);
        if self.kind != kind && !is_same_swing {
            self.started_tick = tick;
        }
        self.kind = kind;
    }

    /// A new swing during a running attack plays it from the start.
    pub fn restart_attack(&mut self, swing_kind: u16, tick: u32) {
        if swing_kind == kind::ATTACK && Self::is_swing(self.kind) {
            self.started_tick = tick;
        }
    }

    fn is_swing(kind: u16) -> bool {
        matches!(kind, kind::ATTACK | kind::SKI_ATTACK)
    }

    pub fn elapsed(&self, tick: u32) -> u32 {
        tick.saturating_sub(self.started_tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{item_id, mount_id};
    use crate::skins::Skins;

    fn adventurer(gear: &[u16]) -> Appearance {
        let mut appearance = Appearance::default();
        appearance.apply_profile(Skins::built_in().requested("adventurer"));
        for &item in gear {
            assert!(appearance.wear(Entry::worn(catalog::item(item).unwrap())));
        }
        appearance
    }

    #[test]
    fn revision_counts_changes_only() {
        let mut look = adventurer(&[item_id::SWORD]);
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
    fn playback_ends_where_it_should() {
        let frames = |p: Playback| (0..5).map(|t| p.frame(t, 3)).collect::<Vec<_>>();
        assert_eq!(frames(Playback::Loop), [0, 1, 2, 0, 1]);
        assert_eq!(frames(Playback::Clamp), [0, 1, 2, 2, 2]);
        assert_eq!(frames(Playback::ReverseClamp), [2, 1, 0, 0, 0]);
    }

    #[test]
    fn presentation_restarts_only_when_it_changes() {
        let look = adventurer(&[item_id::SWORD]);
        let mut shown = Presentation::default();
        shown.update(&look, Life::Alive, Combat::None, false, 5);
        shown.update(&look, Life::Alive, Combat::None, false, 9);
        assert_eq!((shown.kind, shown.started_tick), (kind::IDLE_WALK, 5));
        shown.update(&look, Life::Alive, Combat::Attacking, false, 10);
        shown.restart_attack(kind::ATTACK, 14);
        assert_eq!((shown.kind, shown.elapsed(20)), (kind::ATTACK, 6));
        // Skis change the picture, not the swing.
        shown.update(&look, Life::Alive, Combat::Attacking, true, 14);
        assert_eq!((shown.kind, shown.elapsed(20)), (kind::SKI_ATTACK, 6));
        shown.restart_attack(kind::ATTACK, 15);
        assert_eq!(shown.started_tick, 15);
        shown.update(&look, Life::Alive, Combat::None, true, 16);
        assert_eq!((shown.kind, shown.started_tick), (kind::SKI, 16));
        shown.update(&look, Life::Dead, Combat::Attacking, true, 17);
        assert_eq!((shown.kind, shown.started_tick), (kind::DEATH, 17));
    }
}
