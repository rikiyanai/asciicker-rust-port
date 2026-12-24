//! Enemies and Gromit.

use super::combat::{REACH_UP, SwingOrder};
use super::player::{Body, LookOrigin, Phase, Player};
use super::{MAX_NPCS, Server, TICKS_PER_SECOND, distance_squared, is_level_with};
use crate::appearance::{ENTRY_EQUIPPED, Entry};
use crate::catalog::{self, item_id, profile_id};
use crate::movement::{self, Block, MAX_STEP_UP, Mount};
use crate::protocol::NPC_ID_BASE;
use crate::rapture::standoff::{self, facing_degrees};

pub const MAX_HP: i16 = 50;
/// Force of all walks of NPCs.
const WALK: f32 = 0.5;

const SIGHT: f32 = 50.0;
/// How far above or below an enemy sees, as raw height.
const SIGHT_UP: f32 = 12.0;
/// The same if one of the two stands on a block, enough for steps. In C++ enemies forget everybody
/// as soon as they are on a block.
const SIGHT_UP_ON_BLOCKS: f32 = 52.0;
/// How far ahead NPCs look for blocks in their way.
const LOOK_AHEAD: f32 = 1.0;
/// Enemies come a bit closer than their weapon reaches.
const APPROACH: f32 = 0.8;
const SWING_COOLDOWN: u32 = 12;

const FOLLOW_START: f32 = 9.0;
const FOLLOW_STOP: f32 = 7.0;
const FOLLOW_LOST: f32 = 60.0;
/// Place of the companion beside its owner.
const BESIDE: [f32; 2] = [-4.0, -3.0];

/// The generators give the chances for gear in elevenths.
const GEAR_CHANCES: i32 = 11;

pub struct Npc {
    pub is_active: bool,
    /// Whom a companion belongs to. Enemies have nobody.
    pub owner: Option<u16>,
    pub body: Body,
    /// In world directions.
    pub force: [f32; 2],
    pub facing: f32,
    is_following: bool,
    spawn: [f32; 3],
    respawn_ticks: u32,
}

impl Npc {
    fn new(pos: [f32; 3], spawn: [f32; 3], owner: Option<u16>, respawn_ticks: u32) -> Self {
        Self {
            is_active: true,
            owner,
            body: Body::new(pos, MAX_HP),
            force: [0.0; 2],
            facing: 0.0,
            is_following: false,
            spawn,
            respawn_ticks,
        }
    }

    pub fn is_alive(&self) -> bool {
        self.is_active && !self.body.is_dead()
    }

    pub fn is_enemy(&self) -> bool {
        self.owner.is_none()
    }

    /// Whether the next step moves it. Clients are told, but do not need it.
    pub fn is_walking(&self) -> bool {
        let state = &self.body.actor.state;
        self.force.iter().any(|f| f.abs() > 0.001)
            || state.vel.iter().any(|v| v.abs() > 0.01)
            || !state.is_grounded()
    }

    fn stand(&mut self) {
        self.force = [0.0; 2];
    }

    fn walk(&mut self, force: [f32; 2]) {
        self.force = force;
        self.facing = facing_degrees(force[0], force[1]);
    }

    fn walk_towards(&mut self, offset: [f32; 2], distance: f32, blocks: &[Option<Block>]) {
        if let Some(way) = way_around(blocks, self.body.pos(), offset, distance) {
            self.walk(way.map(|d| d * WALK));
            return;
        }
        self.force = offset.map(|d| d * (WALK / distance));
        self.facing = facing_degrees(offset[0], offset[1]);
    }
}

/// Whether somebody stands on a block, or is about to come down on it.
fn is_on_block(blocks: &[Option<Block>], pos: [f32; 3]) -> bool {
    let reach = movement::radius(Mount::None) * 1.1;
    let mut boxes = blocks.iter().flatten().flat_map(Block::boxes);
    boxes.any(|[low, high]| {
        (0..2).all(|i| low[i] - reach <= pos[i] && pos[i] <= high[i] + reach)
            && (-1.0..=12.0).contains(&(pos[2] - high[2]))
    })
}

/// Which way to go if a block is in the way to a goal at `offset`: along its side, to the corner
/// that makes the shorter trip. In C++ NPCs push against it for ever.
fn way_around(
    blocks: &[Option<Block>],
    pos: [f32; 3],
    offset: [f32; 2],
    distance: f32,
) -> Option<[f32; 2]> {
    // Those who touch a block are outside of this.
    let radius = movement::radius(Mount::None) * 0.9;
    let ahead = offset.map(|d| d / distance * LOOK_AHEAD.min(distance));
    let boxes = blocks.iter().flatten().flat_map(Block::boxes);
    boxes
        .filter(|[low, high]| {
            high[2] > pos[2] + MAX_STEP_UP && low[2] < pos[2] + movement::height(Mount::None)
        })
        .find_map(|[low, high]| {
            let (low, high) = (
                [0, 1].map(|i| low[i] - radius),
                [0, 1].map(|i| high[i] + radius),
            );
            let is_within = |i: usize, v: f32| low[i] < v && v < high[i];
            let is_goal_inside = (0..2).all(|i| is_within(i, pos[i] + offset[i]));
            let is_ahead = (0..2).all(|i| is_within(i, pos[i] + ahead[i]));
            // The axis along the side at which the NPC stands.
            let along = (0..2).find(|&i| is_within(i, pos[i]) && !is_within(1 - i, pos[1 - i]))?;
            let trip = |corner: f32| {
                (corner - pos[along]).abs() + (corner - pos[along] - offset[along]).abs()
            };
            // Exactly along the side they would get stuck on it.
            let is_beyond = pos[1 - along] >= high[1 - along];
            let mut way = [if is_beyond { 0.2 } else { -0.2 }; 2];
            way[along] = if trip(low[along]) < trip(high[along]) {
                -1.0
            } else {
                1.0
            };
            (is_ahead && !is_goal_inside).then_some(way)
        })
}

impl Server {
    pub(super) fn create_npcs(&mut self) {
        let generators = self.map.enemy_generators.clone();
        for generator in &generators {
            for _ in 0..generator.alive_max {
                if self.npcs.len() == MAX_NPCS {
                    return;
                }
                let [x, y, _] = generator.pos;
                let spawn = [x, y, self.ground(x, y, 0.0)];
                let pos = self.beside_spawn(spawn);
                let mut npc = Npc::new(pos, spawn, None, 0);
                let body = &mut npc.body;
                body.dress(profile_id::ADVENTURER, LookOrigin::Default("npc_spawn"));

                let sword = generator.sword.max(0);
                let weapons = sword + generator.crossbow.max(0);
                let mut gear = Vec::new();
                if weapons > 0 {
                    let is_sword = self.rng.below(weapons) < sword;
                    gear.push(if is_sword {
                        item_id::SWORD
                    } else {
                        item_id::CROSSBOW
                    });
                }
                if self.rng.below(GEAR_CHANCES) < generator.armor {
                    gear.push(item_id::ARMOUR);
                }
                if self.rng.below(GEAR_CHANCES) < generator.helmet {
                    gear.push(item_id::HELMET);
                }
                for item in gear.iter().filter_map(|&id| catalog::item(id)) {
                    body.look.wear(Entry {
                        slot: item.slot,
                        item: item.id,
                        style: catalog::STYLE_DEFAULT,
                        flags: ENTRY_EQUIPPED,
                        instance: 0,
                    });
                }
                body.refresh_presentation(self.tick, false);

                // The generators give the shortest and longest time as powers of two in seconds.
                // Some maps have much larger powers, of which processors take the last five bits.
                let [shortest, longest] = [generator.revive_min, generator.revive_max]
                    .map(|power| 1 << (power & 31).min(30));
                let mut seconds = shortest;
                if longest > shortest {
                    seconds += self.rng.below(longest - shortest);
                }
                npc.respawn_ticks = (seconds as u32).saturating_mul(TICKS_PER_SECOND);
                self.npcs.push(npc);
            }
        }
    }

    fn beside_spawn(&mut self, spawn: [f32; 3]) -> [f32; 3] {
        let x = spawn[0] + self.rng.offset();
        let y = spawn[1] + self.rng.offset();
        [x, y, self.ground(x, y, spawn[2])]
    }

    fn beside_owner(&self, owner: [f32; 3]) -> [f32; 3] {
        let [x, y] = [owner[0] + BESIDE[0], owner[1] + BESIDE[1]];
        [x, y, self.ground(x, y, owner[2])]
    }

    /// Gives a new player the companion.
    pub(super) fn add_companion(&mut self, slot: u16, owner: [f32; 3]) {
        let pos = self.beside_owner(owner);
        let mut npc = Npc::new(pos, pos, Some(slot), 0);
        npc.body.dress(
            profile_id::GROMIT,
            LookOrigin::Scene(Some("gromit_companion")),
        );
        npc.body.refresh_presentation(self.tick, false);
        // A player who takes over a slot takes over the companion's id as well.
        match self.npcs.iter().position(|npc| npc.owner == Some(slot)) {
            Some(index) => self.npcs[index] = npc,
            None if self.npcs.len() < MAX_NPCS => self.npcs.push(npc),
            None => {}
        }
    }

    pub(super) fn respawn_npcs(&mut self) {
        for index in 0..self.npcs.len() {
            let npc = &self.npcs[index];
            let is_due = npc.is_active
                && npc.is_enemy()
                && npc.body.is_dead()
                && self.tick - npc.body.death_tick >= npc.respawn_ticks;
            if !is_due {
                continue;
            }
            let pos = self.beside_spawn(npc.spawn);
            let npc = &mut self.npcs[index];
            npc.stand();
            npc.facing = npc.body.actor.state.facing;
            npc.body.death_tick = 0;
            npc.body.hp = MAX_HP;
            npc.body.forget_swing();
            npc.body.teleport(pos);
        }
    }

    /// Decides where the NPCs go in the next tick and whom they hit.
    pub(super) fn think(&mut self) {
        for index in 0..self.npcs.len() {
            if self.npcs[index].is_alive() {
                match self.npcs[index].owner {
                    Some(owner) => self.follow(index, owner),
                    None => self.hunt(index),
                }
            }
        }
    }

    fn follow(&mut self, index: usize, owner: u16) {
        let Some(owner) = self.player(owner) else {
            return;
        };
        let goal = owner.body.pos();
        let (is_in_rapture, is_alive) = (owner.is_in_rapture(), owner.phase == Phase::Alive);
        let beside = self.beside_owner(goal);
        let npc = &mut self.npcs[index];
        let pos = npc.body.pos();
        let [dx, dy] = [goal[0] - pos[0], goal[1] - pos[1]];
        if is_in_rapture {
            let radius = standoff::companion_radius();
            let [body, at] = [goal, pos].map(|p| [p[0], p[1]]);
            let step = standoff::companion_step(body, at, radius, npc.is_following);
            npc.is_following = step.moving;
            if step.moving {
                npc.walk(step.force);
            } else {
                npc.stand();
                npc.facing = facing_degrees(dx, dy);
            }
            return;
        }
        if !is_alive {
            npc.stand();
            return;
        }
        let mut distance = (dx * dx + dy * dy).sqrt();
        if distance > FOLLOW_LOST {
            npc.body.teleport(beside);
            distance = 5.0;
        }
        if distance > FOLLOW_START {
            npc.is_following = true;
        } else if distance < FOLLOW_STOP {
            npc.is_following = false;
        }
        if npc.is_following {
            npc.walk_towards([dx, dy], distance, &self.blocks);
        } else {
            npc.stand();
        }
    }

    fn hunt(&mut self, index: usize) {
        let tick = self.tick;
        let npc = &mut self.npcs[index];
        let pos = npc.body.pos();
        let at = [pos[0], pos[1]];
        let players = || self.players.iter().enumerate();
        let away = players().find_map(|(_, player)| {
            let player = player.as_ref().filter(|p| p.is_in_rapture())?;
            let [x, y, _] = player.body.pos();
            standoff::retreat_force([x, y], at, standoff::retreat_radius())
        });
        if let Some(force) = away {
            npc.walk(force);
            return;
        }

        let mut nearest: Option<(u16, [f32; 3])> = None;
        let mut distance = f32::INFINITY;
        for (slot, player) in players() {
            let can_be_hurt = |p: &&Player| is_target(p) && !p.is_safe(tick);
            let Some(player) = player.as_deref().filter(can_be_hurt) else {
                continue;
            };
            let goal = player.body.pos();
            let d = distance_squared(goal, pos).sqrt();
            let up = if is_on_block(&self.blocks, pos) || is_on_block(&self.blocks, goal) {
                SIGHT_UP_ON_BLOCKS
            } else {
                SIGHT_UP
            };
            if is_level_with(goal, pos, up) && d < distance {
                distance = d;
                nearest = Some((slot as u16, goal));
            }
        }
        let Some((target, goal)) = nearest else {
            npc.stand();
            npc.facing = npc.body.actor.state.facing;
            return;
        };

        let [dx, dy] = [goal[0] - pos[0], goal[1] - pos[1]];
        let weapon = npc.body.look.weapon();
        let range = super::combat::range(weapon, false);
        npc.facing = if [dx, dy] == [0.0; 2] {
            npc.body.actor.state.facing
        } else {
            facing_degrees(dx, dy)
        };
        // From the last tread of steps they would only hit the air above the player.
        let is_too_high = is_on_block(&self.blocks, pos) && !is_level_with(goal, pos, REACH_UP);
        let nearest = if is_too_high { 0.1 } else { range * APPROACH };
        if distance > nearest && distance < SIGHT {
            npc.walk_towards([dx, dy], distance, &self.blocks);
            return;
        }
        npc.stand();
        if distance <= range && self.tick - npc.body.last_swing_tick >= SWING_COOLDOWN {
            npc.body.start_swing(self.tick);
            self.swings.push(SwingOrder {
                attacker: NPC_ID_BASE + index as u16,
                target: Some(target),
                weapon,
            });
        }
    }
}

/// Whether this player can be chased and hit.
pub fn is_target(player: &Player) -> bool {
    player.phase == Phase::Alive
}
