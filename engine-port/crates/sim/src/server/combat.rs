//! Swings, bolts, damage and death.

use std::time::Duration;

use super::items::WorldItem;
use super::npc::is_target;
use super::player::{Body, Phase};
use super::{Server, WATER, distance_squared, is_level_with};
use crate::catalog::{self, Item};
use crate::creatures::{self, Wild};
use crate::movement::{Block, HEIGHT_SCALE, Mount, Surroundings, first_obstacle, height};
use crate::protocol::{Damage, MAX_PLAYERS, NOBODY, NPC_ID_BASE, ServerMessage, Swing};

const RANGE: f32 = 3.0;
const RANGE_TO_NPC: f32 = 3.5;
/// How far above or below a swing reaches, as raw height.
pub const REACH_UP: f32 = 8.0;
const COOLDOWN: Duration = Duration::from_millis(400);

const DAMAGE: i16 = 15;
const DAMAGE_SPREAD: i32 = 16;
const KNOCKBACK: f32 = 15.0;

/// Bolts are shown flying at this height above the feet, and there a wall has to be to stop them
/// or a sword.
const BOLT_HEIGHT: f32 = 4.0 * HEIGHT_SCALE;
const BOLT_TICKS: std::ops::RangeInclusive<u32> = 2..=18;

type Weapon = Option<&'static Item>;

/// A swing of this tick that has not hit yet.
pub struct SwingOrder {
    pub attacker: u16,
    /// Without a target the swing hits everybody around.
    pub target: Option<u16>,
    pub weapon: Weapon,
}

/// A bolt in the air. It always hits, unless the target dies before.
pub struct Projectile {
    attacker: u16,
    from: [f32; 3],
    target: u16,
    distance: f32,
    impact_tick: u32,
}

struct Hit {
    target: u16,
    pos: [f32; 3],
    distance_squared: f32,
}

/// How far a weapon reaches in world units.
pub fn range(weapon: Weapon, to_npc: bool) -> f32 {
    match weapon {
        Some(weapon) if weapon.swing_range > 0.0 => weapon.swing_range,
        _ if to_npc => RANGE_TO_NPC,
        _ => RANGE,
    }
}

/// Whether a swing from `from` hits the character `target` at `pos`: near enough and not behind a
/// wall. `blocks` are all placed ones, and `wild` is what the target is if it is a wild creature.
pub fn is_in_reach(
    map: &dyn Surroundings,
    blocks: impl Iterator<Item = Block>,
    weapon: Weapon,
    from: [f32; 3],
    target: u16,
    wild: Option<&Wild>,
    pos: [f32; 3],
) -> bool {
    let range = range(weapon, target >= NPC_ID_BASE).max(wild.map_or(0.0, |wild| wild.hit_from));
    is_level_with(pos, from, REACH_UP)
        && distance_squared(pos, from) <= range * range
        && wall_between(map, blocks, from, pos).is_none()
}

/// The part of the way of a weapon from one character to another after which something stops it,
/// if anything does. In C++ weapons go through everything.
pub(super) fn wall_between(
    map: &dyn Surroundings,
    blocks: impl Iterator<Item = Block>,
    from: [f32; 3],
    to: [f32; 3],
) -> Option<f32> {
    if map.has_faults_of_cpp() {
        return None;
    }
    let raise = |[x, y, z]: [f32; 3]| [x, y, z + BOLT_HEIGHT];
    first_obstacle(map, blocks, raise(from), raise(to))
}

impl Server {
    /// A player swings, at `target` only if there is one.
    pub(super) fn swing(&mut self, slot: u16, target: Option<u16>, stamp: Duration) {
        let tick = self.tick;
        let Some(player) = self.player_mut(slot).filter(|p| is_target(p)) else {
            return;
        };
        let mount = player.body.look.mount;
        if creatures::mounted(mount).is_some_and(|creature| !creature.rider_fights) {
            return;
        }
        let since = player
            .last_swing_at
            .and_then(|last| stamp.checked_sub(last));
        if since.is_some_and(|since| since < COOLDOWN) {
            if player.offences.add(tick) {
                self.close(slot, "rate_limit_exceeded");
            }
            return;
        }
        let Some(weapon) = player.body.look.weapon() else {
            return;
        };
        player.body.start_swing(tick);
        player.last_swing_at = Some(stamp);
        player.safe_until = 0;
        self.swings.push(SwingOrder {
            attacker: slot,
            target,
            weapon: Some(weapon),
        });
    }

    pub(super) fn resolve_swings(&mut self) {
        for order in std::mem::take(&mut self.swings) {
            self.resolve_swing(&order);
        }
    }

    fn resolve_swing(&mut self, order: &SwingOrder) {
        // Somebody has beaten it in this tick.
        let npc = order.attacker.checked_sub(NPC_ID_BASE).map(usize::from);
        let npc = npc.and_then(|index| self.npcs.get(index));
        if npc.is_some_and(|npc| npc.roaming.is_some() && npc.hunting.is_none()) {
            return;
        }
        let Some(attacker) = self.living(order.attacker) else {
            return;
        };
        let from = attacker.pos();
        let facing = attacker.actor.state.facing;
        let hits = self.hits(order, from);

        let aim = match hits.first() {
            Some(hit) => hit.pos,
            None => {
                let (sin, cos) = ((facing - 90.0) * std::f32::consts::PI / 180.0).sin_cos();
                let range = range(order.weapon, false);
                let end = [from[0] + cos * range, from[1] + sin * range, from[2]];
                let part = wall_between(&*self.surroundings, self.standing_blocks(), from, end);
                let part = part.unwrap_or(1.0);
                [0, 1, 2].map(|i| from[i] + (end[i] - from[i]) * part)
            }
        };
        let units_per_tick = order.weapon.map_or(0.0, |w| w.projectile_units_per_tick);
        let is_shot = units_per_tick > 0.0;
        let height = if is_shot { BOLT_HEIGHT } else { 0.0 };
        let raise = |[x, y, z]: [f32; 3]| [x, y, z + height];
        let swing = Swing {
            attacker: order.attacker,
            target: order.target.unwrap_or(NOBODY),
            weapon: order.weapon.map_or(0, |weapon| weapon.id),
            pos: raise(from),
            dir: facing,
            target_pos: raise(aim),
        };
        self.events.push(&ServerMessage::Swing(swing), None);
        // What hits somebody does not hit a wall as well, except in C++. So nobody wears down
        // their own house while they defend it.
        let is_miss = hits.is_empty() || self.surroundings.has_faults_of_cpp();
        if self.break_blocks
            && is_miss
            && let Some(index) = self.block_in_reach(order.weapon, from, facing)
        {
            self.hit_block(index, from);
        }

        for hit in hits {
            let distance = hit.distance_squared.sqrt();
            if is_shot {
                let ticks = (distance / units_per_tick).ceil() as u32;
                self.projectiles.push(Projectile {
                    attacker: order.attacker,
                    from,
                    target: hit.target,
                    distance,
                    impact_tick: self.tick + ticks.clamp(*BOLT_TICKS.start(), *BOLT_TICKS.end()),
                });
            } else {
                self.damage(order.attacker, from, hit.target, distance);
            }
        }
    }

    /// The index of the nearest placed block ahead that the weapon can break. Of a stack that is
    /// the highest within reach, so that nothing is left in the air.
    fn block_in_reach(&self, weapon: Weapon, from: [f32; 3], facing: f32) -> Option<usize> {
        let power = weapon?.break_power;
        // As for the place of blocks, C++ takes 0 degrees for east here.
        let (sin, cos) = (facing - 90.0).to_radians().sin_cos();
        let is_cpp = self.surroundings.has_faults_of_cpp();
        let is_level = |item: &WorldItem, block: &catalog::Block| {
            if is_cpp {
                return is_level_with(item.pos, from, REACH_UP);
            }
            // Up to a sword's length above the head, but not what one stands on.
            let (bottom, top) = (item.pos[2], item.pos[2] + block.height);
            let highest = from[2] + height(Mount::None) + RANGE * HEIGHT_SCALE;
            bottom < highest && top > from[2] + REACH_UP
        };
        let distance = |item: &WorldItem| {
            let block = item.kind.block.as_ref().filter(|_| item.is_placed)?;
            let reach = range(weapon, false) + block.half_width;
            let squared = distance_squared(item.pos, from);
            let distance = squared.sqrt();
            let ahead = (item.pos[0] - from[0]) * cos + (item.pos[1] - from[1]) * sin;
            let is_hit = (1..=power).contains(&item.kind.break_power)
                && is_level(item, block)
                && squared <= reach * reach
                && (distance <= 0.01 || ahead / distance >= 0.25);
            is_hit.then_some(squared)
        };
        let blocks = self.items.iter().enumerate();
        blocks
            .filter_map(|(index, item)| Some((index, distance(item)?, item.pos[2])))
            .min_by(|(_, a, low), (_, b, high)| a.total_cmp(b).then(high.total_cmp(low)))
            .map(|(index, ..)| index)
    }

    fn hits(&self, order: &SwingOrder, from: [f32; 3]) -> Vec<Hit> {
        let hit = |target: u16| {
            let pos = self.target(target)?.pos();
            let (map, blocks) = (&*self.surroundings, self.standing_blocks());
            is_in_reach(
                map,
                blocks,
                order.weapon,
                from,
                target,
                self.hunting(target),
                pos,
            )
            .then(|| Hit {
                target,
                pos,
                distance_squared: distance_squared(pos, from),
            })
        };
        match order.target {
            Some(target) => hit(target).into_iter().collect(),
            None => (0..NPC_ID_BASE + self.npcs.len() as u16)
                .filter(|&target| target != order.attacker)
                .filter_map(hit)
                .collect(),
        }
    }

    pub(super) fn land_projectiles(&mut self) {
        let tick = self.tick;
        let (landed, flying) = std::mem::take(&mut self.projectiles)
            .into_iter()
            .partition(|bolt| tick >= bolt.impact_tick);
        self.projectiles = flying;
        for bolt in landed {
            self.damage(bolt.attacker, bolt.from, bolt.target, bolt.distance);
        }
    }

    pub(super) fn damage(&mut self, attacker: u16, from: [f32; 3], target: u16, distance: f32) {
        let is_safe = self.player(target).is_some_and(|p| p.is_safe(self.tick));
        if is_safe || self.target(target).is_none() {
            return;
        }
        let amount = match self.hunting(attacker) {
            Some(wild) => wild.damage,
            None => DAMAGE + self.rng.below(DAMAGE_SPREAD) as i16,
        };
        let radius = 0.6 + self.rng.below(20) as f32 * 0.1;
        let Some(body) = self.body_mut(target) else {
            return;
        };
        let hp = body.hp - amount;
        body.hp = hp.max(0);
        let pos = body.pos();
        if target < NPC_ID_BASE && distance > 0.01 {
            // Skis shed momentum much more slowly than feet.
            let push = KNOCKBACK * if body.on_skis { 0.08 } else { 1.0 } / distance;
            let impulse = &mut body.actor.state.impulse;
            impulse[0] += (pos[0] - from[0]) * push;
            impulse[1] += (pos[1] - from[1]) * push;
        }
        let damage = Damage {
            amount: amount as u8,
            target,
            attacker,
            new_hp: hp,
        };
        self.events.push(&ServerMessage::Damage(damage), None);
        self.add_blood(pos[0], pos[1], radius);
        if hp <= 0 {
            match target.checked_sub(NPC_ID_BASE) {
                Some(index) if self.hunting(target).is_some() => self.tame(index.into()),
                _ => self.kill(target, attacker),
            }
        }
    }

    fn kill(&mut self, target: u16, killer: u16) {
        let tick = self.tick;
        if let Some(player) = self.player_mut(target) {
            player.body.death_tick = tick;
            player.body.forget_swing();
            player.last_swing_at = None;
            player.death_ground_z = player.body.pos()[2];
            self.drop_everything(target);
            if let Some(player) = self.player_mut(target) {
                player.phase = Phase::Dead;
            }
        } else if let Some(body) = self.body_mut(target) {
            body.death_tick = tick;
            let [x, y, z] = body.pos();
            let floor = self.ground(x, y, z).max(WATER);
            if let Some(body) = self.body_mut(target) {
                body.teleport([x, y, floor]);
                body.actor.state.contact = 1.0;
            }
        }
        let death = ServerMessage::Death {
            dead: target,
            killer,
        };
        self.events.push(&death, None);
    }

    /// What this is, if it is a wild creature.
    fn hunting(&self, id: u16) -> Option<&'static Wild> {
        let npc = self.npcs.get(usize::from(id.checked_sub(NPC_ID_BASE)?))?;
        Some(npc.hunting.as_ref()?.wild)
    }

    /// The body with this protocol id.
    fn body_mut(&mut self, id: u16) -> Option<&mut Body> {
        match id.checked_sub(NPC_ID_BASE) {
            None => Some(&mut self.player_mut(id)?.body),
            Some(index) => Some(&mut self.npcs.get_mut(usize::from(index))?.body),
        }
    }

    /// Anybody alive who may swing.
    fn living(&self, id: u16) -> Option<&Body> {
        match id.checked_sub(NPC_ID_BASE) {
            None => self.player(id).filter(|p| is_target(p)).map(|p| &p.body),
            Some(index) => {
                let npc = self.npcs.get(usize::from(index))?;
                npc.is_alive().then_some(&npc.body)
            }
        }
    }

    /// Anybody who can be hit; nobody hits companions.
    fn target(&self, id: u16) -> Option<&Body> {
        let index = id.checked_sub(NPC_ID_BASE).map(usize::from);
        let is_companion = index.is_some_and(|i| self.npcs.get(i).is_some_and(|n| !n.is_enemy()));
        self.living(id).filter(|_| !is_companion)
    }
}

const _: () = assert!(MAX_PLAYERS == NPC_ID_BASE as usize);
