//! Enemies, Gromit and the creatures that nobody rides.

use super::combat::{REACH_UP, SwingOrder};
use super::player::{Body, LookOrigin, Phase, Player};
use super::{MAX_NPCS, Server, TICKS_PER_SECOND, WATER, distance_squared, is_level_with};
use crate::appearance::Entry;
use crate::catalog::{self, item_id, kind, profile_id};
use crate::creatures::{Creature, Roaming, STRIKE_TICKS, WAIT_RADIUS, Wild};
use crate::movement::{self, Actor, Block, MAX_STEP_UP, Mount, MoveInput, StepWorld};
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

/// Creatures do not climb steeper slopes, in radians.
const STEEPEST: f32 = 0.87;
const PATIENCE: u32 = 30;
/// Places for a creature are tried in squares with these steps up to this distance.
const PLACE_STEP: i32 = 8;
const PLACE_STEPS: i32 = 8;
/// So far from the start and from each other.
const ROOM: f32 = 20.0;

/// The generators give the chances for gear in elevenths.
const GEAR_CHANCES: i32 = 11;

pub struct Npc {
    pub(super) skier: bool,
    patrol_start: u32,
    pub is_active: bool,
    /// Whom a companion belongs to. Others have nobody.
    pub owner: Option<u16>,
    /// Set for creatures. While somebody rides one it is not active.
    pub roaming: Option<(&'static Creature, Roaming)>,
    /// Set for creatures that nobody has beaten yet.
    pub hunting: Option<Hunting>,
    pub body: Body,
    /// In world directions.
    pub force: [f32; 2],
    pub facing: f32,
    is_following: bool,
    crowded_ticks: u8,
    spawn: [f32; 3],
    respawn_ticks: u32,
    /// For so many steps a creature has hardly moved although it walks.
    stuck_steps: u32,
}

/// What a wild creature is up to.
pub struct Hunting {
    pub wild: &'static Wild,
    /// Ticks into an attack. It stays there while its prey is out of reach.
    strike: Option<u32>,
    rest: u32,
}

impl Npc {
    fn new(pos: [f32; 3], spawn: [f32; 3], owner: Option<u16>, respawn_ticks: u32) -> Self {
        Self {
            is_active: true,
            owner,
            roaming: None,
            hunting: None,
            body: Body::new(pos, MAX_HP),
            force: [0.0; 2],
            facing: 0.0,
            is_following: false,
            skier: false,
            patrol_start: 0,
            crowded_ticks: 0,
            spawn,
            respawn_ticks,
            stuck_steps: 0,
        }
    }

    pub fn is_alive(&self) -> bool {
        self.is_active && !self.body.is_dead()
    }

    pub fn is_enemy(&self) -> bool {
        self.owner.is_none() && (self.roaming.is_none() || self.hunting.is_some())
    }

    pub fn max_hp(&self) -> i16 {
        self.hunting.as_ref().map_or(MAX_HP, |h| h.wild.health)
    }

    /// Shows the attack of a wild creature, which has no weapon that would.
    pub fn refresh_presentation(&mut self, tick: u32) {
        self.body.refresh_presentation(tick, false);
        if self.skier
            && self.body.on_skis
            && self.body.combat == crate::appearance::Combat::Attacking
        {
            self.body.presentation.kind = kind::SKI_ATTACK;
            self.body.presentation.started_tick = self.body.last_swing_tick;
        }
        if let Some(ticks) = self.hunting.as_ref().and_then(|hunting| hunting.strike) {
            let presentation = &mut self.body.presentation;
            presentation.kind = kind::ATTACK;
            presentation.started_tick = tick.saturating_sub(ticks);
        }
    }

    /// Whether the next step moves it. Clients are told, but do not need it.
    pub fn is_walking(&self) -> bool {
        let state = &self.body.actor.state;
        self.force.iter().any(|f| f.abs() > 0.001)
            || state.vel.iter().any(|v| v.abs() > 0.01)
            || !state.is_grounded()
    }

    /// Moves a creature by one step. It turns away from what is in its way.
    pub fn roam_step(&mut self, is_anybody_there: bool, world: &StepWorld) {
        let Some((creature, roaming)) = &mut self.roaming else {
            return;
        };
        let gait = match &self.hunting {
            Some(hunting) => Some(hunting.wild.gait),
            None => creature.roaming,
        };
        let gait = gait.unwrap_or(creature.ridden);
        let actor = &mut self.body.actor;
        let is_walking = is_anybody_there && self.force != [0.0; 2];
        let [x, y] = if is_walking { self.force } else { [0.0; 2] };
        let input = MoveInput {
            force: [x, y, 0.0],
            ..MoveInput::default()
        };
        let is_free = actor.step_creature(&input, gait, self.body.mount, world);
        if self.hunting.is_some() {
            actor.state.facing = self.facing;
            return;
        }
        let state = &actor.state;
        if !is_walking {
            self.stuck_steps = 0;
            return;
        }
        let speed = state.vel[0].hypot(state.vel[1]);
        // Slopes and turns make it slow, but not that slow.
        let is_slow = speed < movement::FULL_SPEED * gait.pace * 0.3;
        self.stuck_steps = if is_slow { self.stuck_steps + 1 } else { 0 };
        if !is_free || state.slope > STEEPEST || self.stuck_steps > PATIENCE {
            let turn = movement::turn_between(state.facing, roaming.heading);
            // It finishes turning away before it judges the next thing in its way.
            if turn.abs() < 6.0 {
                roaming.turn_away(creature.name, [state.pos[0], state.pos[1]]);
                self.stuck_steps = 0;
            }
        }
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
        let skins = self.config.skins;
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
                let skin = skins
                    .profile(profile_id::ADVENTURER)
                    .unwrap_or(skins.requested(""));
                body.dress(skin, LookOrigin::Default("npc_spawn"));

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
                    body.look.wear(Entry::worn(item));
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

    fn beside_owner(&self, owner: [f32; 3], yaw: f32) -> [f32; 3] {
        let [dx, dy] = if self.companion_spacing {
            let (sin, cos) = yaw.to_radians().sin_cos();
            [7.0 * cos, 7.0 * sin]
        } else {
            BESIDE
        };
        let [x, y] = [owner[0] + dx, owner[1] + dy];
        [x, y, self.ground(x, y, owner[2])]
    }

    pub(super) fn spawn_skier(&mut self, owner: [f32; 3]) {
        if self.npcs.len() >= MAX_NPCS || self.npcs.iter().any(|n| n.skier) {
            return;
        }
        let Some(skin) = self.config.skins.profile(profile_id::COOKER) else {
            return;
        };
        let x = owner[0] - 14.0;
        let y = owner[1] + 12.0;
        let pos = [x, y, self.ground(x, y, owner[2])];
        let mut npc = Npc::new(pos, pos, None, 15 * TICKS_PER_SECOND);
        npc.skier = true;
        npc.patrol_start = self.tick + 5 * TICKS_PER_SECOND;
        npc.body
            .dress(skin, LookOrigin::Scene(Some("cooker_player")));
        npc.body.on_skis = true;
        npc.body.refresh_presentation(self.tick, false);
        self.npcs.push(npc);
    }

    /// Gives a new player the companion.
    pub(super) fn add_companion(&mut self, slot: u16, owner: [f32; 3], yaw: f32) {
        let Some(skin) = self.config.skins.profile(profile_id::GROMIT) else {
            return;
        };
        let pos = self.beside_owner(owner, yaw);
        let mut npc = Npc::new(pos, pos, Some(slot), 0);
        let origin = LookOrigin::Scene(Some("gromit_companion"));
        npc.body.dress(skin, origin);
        npc.body.refresh_presentation(self.tick, false);
        // A player who takes over a slot takes over the companion's id as well.
        match self.npcs.iter().position(|npc| npc.owner == Some(slot)) {
            Some(index) => self.npcs[index] = npc,
            None if self.npcs.len() < MAX_NPCS => self.npcs.push(npc),
            None => {}
        }
    }

    /// Adds a creature without a rider. Returns its place among the NPCs, or `None` if there are too
    /// many.
    pub(super) fn add_creature(
        &mut self,
        creature: &'static Creature,
        pos: [f32; 3],
    ) -> Option<usize> {
        if self.npcs.len() == MAX_NPCS {
            return None;
        }
        let mut npc = Npc::new(pos, pos, None, 0);
        let look = match &creature.wild {
            Some(wild) => (wild.profile, wild.skin),
            None => (creature.profile, creature.skin),
        };
        npc.body.look.contract_version = catalog::CONTRACT_VERSION;
        (npc.body.look.profile, npc.body.look.skin) = look;
        npc.body.look.revision = 1;
        npc.body.mount = Mount::Wolf;
        npc.roaming = Some((creature, Roaming::around([pos[0], pos[1]], 0.0)));
        npc.hunting = creature.wild.as_ref().map(|wild| Hunting {
            wild,
            strike: None,
            rest: 0,
        });
        npc.body.hp = npc.max_hp();
        self.npcs.push(npc);
        let index = self.npcs.len() - 1;
        self.free_creature(index, pos, 0.0);
        Some(index)
    }

    /// Leaves a creature at `pos`, where it roams from now on.
    pub(super) fn free_creature(&mut self, index: usize, pos: [f32; 3], facing: f32) {
        let npc = &mut self.npcs[index];
        npc.is_active = true;
        npc.body.actor = Actor::standing(pos);
        npc.body.actor.state.facing = facing;
        npc.facing = facing;
        npc.stand();
        npc.stuck_steps = 0;
        if let Some((_, roaming)) = &mut npc.roaming {
            *roaming = Roaming::around([pos[0], pos[1]], facing);
        }
        npc.body.refresh_presentation(self.tick, false);
    }

    /// A wild creature that has been beaten can be ridden from now on.
    pub(super) fn tame(&mut self, index: usize) {
        let npc = &mut self.npcs[index];
        let Some((creature, _)) = npc.roaming else {
            return;
        };
        npc.hunting = None;
        npc.body.hp = MAX_HP;
        npc.body.look.profile = creature.profile;
        npc.body.look.skin = creature.skin;
        npc.body.look.revision += 1;
        let (pos, facing) = (npc.body.pos(), npc.body.actor.state.facing);
        self.free_creature(index, pos, facing);
    }

    /// Dry and open ground for a creature near the start. Wild ones do not see those who start.
    pub(super) fn place_for(&self, creature: &Creature) -> Option<[f32; 3]> {
        let [x, y, _] = self.map.player_start?.pos;
        let middle = [x + creature.from_start[0], y + creature.from_start[1]];
        let others = self.npcs.iter().filter(|npc| npc.roaming.is_some());
        let others: Vec<_> = others.map(|npc| npc.body.pos()).collect();
        let from_start = creature.wild.as_ref().map_or(ROOM, |wild| wild.sight + 8.0);
        let is_apart = |pos: [f32; 3]| {
            let mut near = others.iter();
            distance_squared([x, y, 0.0], pos) >= from_start * from_start
                && near.all(|&other| distance_squared(other, pos) >= ROOM * ROOM)
        };
        (0..=PLACE_STEPS).find_map(|ring| {
            let square = (-ring..=ring).flat_map(|dy| (-ring..=ring).map(move |dx| [dx, dy]));
            let mut edge = square.filter(|[dx, dy]| dx.abs().max(dy.abs()) == ring);
            edge.find_map(|offset| {
                let [x, y] = [0, 1].map(|i| middle[i] + (offset[i] * PLACE_STEP) as f32);
                let pos = [x, y, self.surroundings.terrain_height(x, y)?];
                (is_apart(pos) && self.is_open(pos)).then_some(pos)
            })
        })
    }

    /// Whether somebody can walk from here to all sides, on dry ground that is about level.
    fn is_open(&self, pos: [f32; 3]) -> bool {
        const REACH: f32 = 8.0;
        const LEVEL: f32 = 77.0;
        let [x, y, z] = pos;
        let world = StepWorld {
            map: &*self.surroundings,
            blocks: &[],
            sphere: self.config.sphere.as_ref(),
            water: WATER,
            time_us: 0,
        };
        z > WATER
            && [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]]
                .into_iter()
                .all(|[dx, dy]: [f32; 2]| {
                    let goal = [x + dx * REACH, y + dy * REACH];
                    let ground = self.surroundings.terrain_height(goal[0], goal[1]);
                    if ground.is_none_or(|g| g <= WATER || (g - z).abs() > LEVEL) {
                        return false;
                    }
                    let mut actor = Actor::standing(pos);
                    let input = MoveInput {
                        force: [dx, dy, 0.0],
                        ..MoveInput::default()
                    };
                    (0..60).any(|_| {
                        actor.step_player(&input, Mount::Wolf, &world);
                        let [x, y, _] = actor.state.pos;
                        (x - goal[0]) * dx + (y - goal[1]) * dy >= 0.0
                    })
                })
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
                    _ if self.npcs[index].hunting.is_some() => self.stalk(index),
                    _ if self.npcs[index].roaming.is_some() => self.roam(index),
                    Some(owner) => self.follow(index, owner),
                    None => self.hunt(index),
                }
            }
        }
    }

    /// A creature waits for those who could mount it, and goes about otherwise.
    fn roam(&mut self, index: usize) {
        let pos = self.npcs[index].body.pos();
        let mut players = self.players.iter().flatten();
        let is_awaited = players.any(|player| {
            player.phase == Phase::Alive
                && player.body.mount == Mount::None
                && distance_squared(player.body.pos(), pos) <= WAIT_RADIUS * WAIT_RADIUS
        });
        let npc = &mut self.npcs[index];
        let Some((creature, roaming)) = &mut npc.roaming else {
            return;
        };
        if !is_awaited {
            roaming.go_on(creature.name, [pos[0], pos[1]]);
        }
        let is_walking = roaming.is_walking && creature.roaming.is_some();
        npc.force = if is_walking && !is_awaited {
            let (sin, cos) = roaming.heading.to_radians().sin_cos();
            [sin, -cos]
        } else {
            [0.0; 2]
        };
    }

    /// A wild creature goes for the nearest player on foot and bites.
    fn stalk(&mut self, index: usize) {
        let tick = self.tick;
        let npc = &mut self.npcs[index];
        let Some(hunting) = &mut npc.hunting else {
            return;
        };
        let wild = hunting.wild;
        let pos = npc.body.pos();
        hunting.rest = hunting.rest.saturating_sub(1);
        let players = self.players.iter().enumerate();
        let prey = players.filter_map(|(slot, player)| {
            let is_prey =
                |p: &&Player| is_target(p) && !p.is_safe(tick) && p.body.mount == Mount::None;
            let goal = player.as_deref().filter(is_prey)?.body.pos();
            Some((slot as u16, goal, distance_squared(goal, pos).sqrt()))
        });
        let nearest = prey.min_by(|(.., a), (.., b)| a.total_cmp(b));
        let Some((target, goal, distance)) = nearest.filter(|(.., d)| *d <= wild.sight) else {
            hunting.strike = None;
            npc.stand();
            return;
        };
        let offset = [goal[0] - pos[0], goal[1] - pos[1]];
        if distance > 0.0 {
            npc.facing = facing_degrees(offset[0], offset[1]);
        }
        let blocks = self.blocks.iter().flatten().copied();
        let is_out_of_reach = distance > wild.bite.swing_range
            || !is_level_with(goal, pos, REACH_UP)
            || super::combat::wall_between(&*self.surroundings, blocks, pos, goal).is_some();
        if is_out_of_reach && distance > 0.1 {
            let straight = offset.map(|d| d / distance);
            npc.force = way_around(&self.blocks, pos, offset, distance).unwrap_or(straight);
            return;
        }
        npc.force = [0.0; 2];
        let [draw_back, strike, recover] = STRIKE_TICKS;
        hunting.strike = match hunting.strike {
            None => (hunting.rest == 0).then_some(0),
            Some(ticks) if ticks + 1 == draw_back + strike + recover => {
                hunting.rest = wild.rest;
                None
            }
            Some(ticks) => Some(ticks + 1),
        };
        if hunting.strike == Some(draw_back) {
            self.swings.push(SwingOrder {
                attacker: NPC_ID_BASE + index as u16,
                target: Some(target),
                weapon: Some(&wild.bite),
            });
        }
    }

    fn follow(&mut self, index: usize, owner: u16) {
        let Some(owner) = self.player(owner) else {
            return;
        };
        let yaw = owner.intent.yaw;
        let goal = owner.body.pos();
        let (is_in_rapture, is_alive) = (owner.is_in_rapture(), owner.phase == Phase::Alive);
        let pos = self.npcs[index].body.pos();
        let [dx, dy] = [goal[0] - pos[0], goal[1] - pos[1]];
        let distance = (dx * dx + dy * dy).sqrt();
        let (sin, cos) = yaw.to_radians().sin_cos();
        let lateral = dx * cos + dy * sin;
        // Give crossings time to clear naturally. A companion pinned against
        // scenery uses the lost companion recovery on the opposite flank.
        let crowded = self.companion_spacing
            && is_alive
            && !is_in_rapture
            && distance <= FOLLOW_START
            && lateral.abs() < 4.5;
        let ticks = if crowded {
            self.npcs[index].crowded_ticks + 1
        } else {
            0
        };
        let npc = &mut self.npcs[index];
        npc.crowded_ticks = ticks;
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
        if distance > FOLLOW_LOST || ticks >= 18 {
            let side = if crowded && lateral <= 0.0 {
                yaw + 180.0
            } else {
                yaw
            };
            let beside = self.beside_owner(goal, side);
            let npc = &mut self.npcs[index];
            npc.crowded_ticks = 0;
            npc.body.teleport(beside);
            npc.is_following = false;
            npc.stand();
            return;
        }
        // Radial separation alone still lets the companion stand directly
        // in front of the player. Step toward the nearer flank in solo play.
        if self.companion_spacing && distance <= FOLLOW_START {
            if lateral.abs() < 6.0 {
                npc.is_following = false;
                let flank = if lateral > 0.0 { -7.0 } else { 7.0 };
                let shift = [dx + cos * flank, dy + sin * flank];
                let speed = 0.25 / shift[0].hypot(shift[1]).max(1.0);
                npc.walk(shift.map(|v| v * speed));
                return;
            }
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
        if self.npcs[index].skier && self.tick < self.npcs[index].patrol_start {
            self.npcs[index].stand();
            return;
        }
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
            let up = if npc.skier {
                192.0
            } else if is_on_block(&self.blocks, pos) || is_on_block(&self.blocks, goal) {
                SIGHT_UP_ON_BLOCKS
            } else {
                SIGHT_UP
            };
            if is_level_with(goal, pos, up) && d < distance {
                distance = d;
                nearest = Some((slot as u16, goal));
            }
        }
        if npc.skier && distance >= SIGHT {
            let (s, c) = (tick as f32 * 0.024).sin_cos();
            let dx = npc.spawn[0] + 12.0 * c - pos[0];
            let dy = npc.spawn[1] + 12.0 * s - pos[1];
            npc.walk_towards([dx, dy], dx.hypot(dy).max(1.0), &self.blocks);
            return;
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
        // Behind a wall they go on until they see the player.
        let blocks = self.blocks.iter().flatten().copied();
        let is_covered = distance <= nearest
            && super::combat::wall_between(&*self.surroundings, blocks, pos, goal).is_some();
        if (distance > nearest || is_covered) && distance < SIGHT {
            npc.walk_towards([dx, dy], distance, &self.blocks);
            return;
        }
        npc.stand();
        let cooldown = if npc.skier {
            2 * TICKS_PER_SECOND
        } else {
            SWING_COOLDOWN
        };
        if distance <= range && self.tick - npc.body.last_swing_tick >= cooldown {
            if npc.skier {
                // The patrol has an intrinsic strike with no weapon equipped.
                npc.body.last_swing_tick = self.tick;
                npc.body.last_swing_kind = kind::ATTACK;
                npc.body
                    .presentation
                    .restart_attack(kind::ATTACK, self.tick);
            } else {
                npc.body.start_swing(self.tick);
            }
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
