//! What the server knows about an actor and about the connection of a player.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use crate::appearance::{Appearance, Combat, Life, Locomotion, Presentation};
use crate::catalog::kind;
use crate::movement::{Actor, Mount, MoveInput};
use crate::protocol;
use crate::skins::Skin;

/// The body of a player or an NPC.
pub struct Body {
    pub actor: Actor,
    pub mount: Mount,
    pub on_skis: bool,
    pub hp: i16,
    /// 0 for the living.
    pub death_tick: u32,
    pub look: Appearance,
    pub presentation: Presentation,
    pub life: Life,
    pub combat: Combat,
    /// 0 if there was no swing.
    pub last_swing_tick: u32,
    pub last_swing_kind: u16,
}

impl Body {
    pub fn new(pos: [f32; 3], hp: i16) -> Self {
        Self {
            actor: Actor::standing(pos),
            mount: Mount::None,
            on_skis: false,
            hp,
            death_tick: 0,
            look: Appearance::default(),
            presentation: Presentation::default(),
            life: Life::None,
            combat: Combat::None,
            last_swing_tick: 0,
            last_swing_kind: kind::IDLE_WALK,
        }
    }

    pub fn pos(&self) -> [f32; 3] {
        self.actor.state.pos
    }

    pub fn is_dead(&self) -> bool {
        self.death_tick != 0
    }

    /// Puts the body in the air at `pos`; the next step finds the ground.
    pub fn teleport(&mut self, pos: [f32; 3]) {
        let state = &mut self.actor.state;
        state.pos = pos;
        state.vel = [0.0; 3];
        state.contact = 0.0;
        state.slope = 0.0;
    }

    pub fn dress(&mut self, skin: &Skin, origin: LookOrigin) {
        let (source, subject, key) = match origin {
            LookOrigin::Default(key) => (1, 3, key),
            LookOrigin::Scene(key) => (3, 4, key.unwrap_or(&skin.slug)),
        };
        self.look.apply_profile(skin);
        self.look.source_kind = source;
        self.look.projection_kind = 1;
        self.look.subject_kind = subject;
        self.look.subject_key[..key.len()].copy_from_slice(key.as_bytes());
    }

    pub fn start_swing(&mut self, tick: u32) {
        self.last_swing_tick = tick;
        self.last_swing_kind = self.look.swing_kind();
        self.presentation.restart_attack(self.last_swing_kind, tick);
    }

    pub fn forget_swing(&mut self) {
        self.last_swing_tick = 0;
        self.last_swing_kind = kind::IDLE_WALK;
    }

    /// `rides` allows for falling, which only players are shown to do.
    pub fn refresh_presentation(&mut self, tick: u32, is_player: bool) {
        let is_dead = self.is_dead();
        let state = &self.actor.state;
        self.life = if is_dead { Life::Dead } else { Life::Alive };
        self.presentation.locomotion = if is_player {
            let is_mounted = self.mount != Mount::None;
            let moves = Locomotion::of_player(is_dead, is_mounted, state.is_grounded(), state.vel);
            match moves {
                // Whoever only glides stands on the skis.
                Locomotion::Moving if self.on_skis && state.walk < 0 => Locomotion::Idle,
                Locomotion::Idle if self.on_skis && state.walk >= 0 => Locomotion::Moving,
                _ => moves,
            }
        } else {
            Locomotion::of_npc(is_dead, state.vel)
        };
        let is_attacking = !is_dead
            && self.last_swing_tick != 0
            && self.last_swing_kind == kind::ATTACK
            && tick - self.last_swing_tick < self.look.swing_ticks();
        self.combat = if is_attacking {
            Combat::Attacking
        } else {
            Combat::None
        };
        self.presentation
            .update(&self.look, self.life, self.combat, self.on_skis, tick);
    }

    /// After a change of gear: a swing with another kind of weapon is over.
    pub fn refresh_after_gear(&mut self, tick: u32) {
        let swing_kind = self.look.swing_kind();
        if self.last_swing_tick != 0 && self.last_swing_kind != swing_kind {
            self.last_swing_tick = 0;
            self.last_swing_kind = swing_kind;
        }
        self.refresh_presentation(tick, true);
    }
}

/// Where a look comes from, with the key of its subject. Tells clients nothing they use.
pub enum LookOrigin {
    Default(&'static str),
    /// Without a key it is the name of the profile.
    Scene(Option<&'static str>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// Has a connection but has not asked to join yet.
    #[default]
    Connecting,
    Alive,
    Dead,
    Respawning {
        since: u32,
    },
    /// Removed at the end of the tick.
    Leaving,
}

/// A player, or somebody who may become one.
pub struct Player {
    pub phase: Phase,
    /// The connection is gone and the transport waits for the slot.
    pub is_disconnected: bool,
    /// Empty before joining.
    pub name: String,
    pub body: Body,
    pub spawn: [f32; 3],
    pub terrain_z: f32,
    /// Where the body lay before the beam lifted it.
    pub death_ground_z: f32,

    /// The last input with the tick in which it came.
    pub latest_input: Option<(u32, protocol::MoveInput)>,
    /// An input of this tick that a later one has replaced asked for a jump.
    pub missed_jump: bool,
    pub newest_seq: Option<u16>,
    pub intent: MoveInput,
    pub applied_seq: u16,

    pub last_swing_at: Option<Duration>,
    /// The first tick in which the player can be hurt.
    pub safe_until: u32,
    /// 0 if the skin was never changed.
    pub last_skin_change: u32,
    pub offences: Offences,
    pub view: View,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            phase: Phase::Connecting,
            is_disconnected: false,
            name: String::new(),
            body: Body::new([0.0; 3], MAX_HP),
            spawn: [0.0; 3],
            terrain_z: 0.0,
            death_ground_z: 0.0,
            latest_input: None,
            missed_jump: false,
            newest_seq: None,
            intent: MoveInput::default(),
            applied_seq: 0,
            last_swing_at: None,
            safe_until: 0,
            last_skin_change: 0,
            offences: Offences::default(),
            view: View::default(),
        }
    }
}

pub const MAX_HP: i16 = 100;

impl Player {
    /// Whether the player came so recently that nobody can hurt them.
    pub fn is_safe(&self, tick: u32) -> bool {
        tick < self.safe_until
    }

    pub fn is_in_world(&self) -> bool {
        !self.name.is_empty()
    }

    /// Whether the beam holds the body.
    pub fn is_in_rapture(&self) -> bool {
        matches!(self.phase, Phase::Dead | Phase::Respawning { .. })
    }

    pub fn refresh_presentation(&mut self, tick: u32) {
        self.body.refresh_presentation(tick, true);
    }
}

/// Counts misbehaviour of a client.
#[derive(Default)]
pub struct Offences {
    ticks: VecDeque<u32>,
    /// The last tick with a move, and the moves in it.
    moves: (u32, u32),
}

impl Offences {
    const WINDOW_TICKS: u32 = 60 * super::TICKS_PER_SECOND;
    const MAX: usize = 10;
    const MAX_MOVES_PER_TICK: u32 = 12;

    /// True if the client has to go.
    pub fn add(&mut self, tick: u32) -> bool {
        self.ticks.push_back(tick);
        self.ticks.retain(|&then| tick - then <= Self::WINDOW_TICKS);
        self.ticks.len() >= Self::MAX
    }

    /// Too many moves in a tick are one offence. True if the client has to go.
    pub fn count_move(&mut self, tick: u32) -> bool {
        if self.moves.0 != tick {
            self.moves = (tick, 0);
        }
        self.moves.1 += 1;
        self.moves.1 == Self::MAX_MOVES_PER_TICK + 1 && self.add(tick)
    }
}

/// What a client has been told.
#[derive(Default)]
pub struct View {
    /// Sequence number and tick of the last snapshots.
    snapshots: VecDeque<(u16, u32)>,
    acknowledged: Option<u16>,
    /// Ids in the last snapshot. Those of NPCs follow those of players.
    pub visible: Vec<u16>,
    pub looks: HashMap<u16, protocol::Appearance>,
}

impl View {
    const MEMORY: usize = 32;

    fn tick_of(&self, seq: u16) -> Option<u32> {
        let sent = self.snapshots.iter().rev().find(|sent| sent.0 == seq)?;
        Some(sent.1)
    }

    pub fn acknowledge(&mut self, seq: u16) {
        let previous = self.acknowledged.and_then(|seq| self.tick_of(seq));
        if self.tick_of(seq).is_some_and(|tick| Some(tick) >= previous) {
            self.acknowledged = Some(seq);
        }
    }

    pub fn remember(&mut self, seq: u16, tick: u32, visible: Vec<u16>) {
        if self.snapshots.len() == Self::MEMORY {
            self.snapshots.pop_front();
        }
        self.snapshots.push_back((seq, tick));
        self.visible = visible;
    }

    /// Whether the client has seen a snapshot and can be told of changes only.
    pub fn knows_anything(&self) -> bool {
        self.acknowledged.is_some()
    }
}

/// Whether `seq` follows `last`; the numbers wrap around.
pub fn is_newer(seq: u16, last: u16) -> bool {
    seq.wrapping_sub(last) as i16 > 0
}
