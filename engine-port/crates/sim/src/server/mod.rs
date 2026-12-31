//! The authoritative game: everything that happens is decided here and told to the clients.
//!
//! Port of C++ `server/server_tick.cpp`. One [`Server`] serves a WebSocket or, for a single
//! player, a transport in memory. Its owner calls [`Server::update`] once per frame.

pub mod blocks;
mod combat;
mod events;
mod items;
mod join;
mod npc;
mod player;
mod rng;
mod snapshot;
pub mod testing;

#[cfg(all(test, windows, target_env = "gnu"))]
mod replay;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use web_time::Instant;

use crate::creatures::{self, Creature};
use crate::map_data::MapData;
use crate::movement::spherical::Sphere;
use crate::movement::{self, Block, STEP_US, STEPS_PER_TICK, StepWorld, Surroundings};
use crate::protocol::{ClientMessage, Contract, MAX_PLAYERS, TICK_US, move_flags};
use crate::rapture::timeline;
use crate::skins::Skins;
use crate::transport::{Health, ServerEvent, ServerTransport, close_code};

pub use combat::is_in_reach;
use combat::{Projectile, SwingOrder};
use events::Events;
pub use items::PICKUP_RADIUS;
use items::WorldItem;
use npc::Npc;
use player::{Phase, Player};
pub use rng::Rng;

pub const WATER: f32 = 55.0;

const MAX_NPCS: usize = 128;
const MAX_ITEMS: usize = 256;
/// Longest pause that is caught up with.
const MAX_LAG: Duration = Duration::from_micros(83_333);
/// Messages of one client that may wait for the next tick.
const MAX_WAITING_PER_CLIENT: usize = 64;
const MAX_EVENTS_PER_TICK: usize = MAX_PLAYERS * 8;
/// A client that is silent for longer stands still.
const INPUT_LIFETIME: u32 = 6;
pub const TICKS_PER_SECOND: u32 = 30;

pub struct ServerConfig {
    /// 1 to 50, the same as for the transport.
    pub max_players: u8,
    /// What a client has to bring to be let in.
    pub contract: Contract,
    /// Set if the map covers a sphere.
    pub sphere: Option<Sphere>,
    /// Lets players fly and choose the height of a block (C++ `ASCIICKER_DEBUG_FLY_MODE`).
    pub fly: bool,
    /// What players and creatures can look like, and with that who can use which gear.
    pub skins: &'static Skins,
}

pub struct Server {
    config: ServerConfig,
    map: MapData,
    surroundings: Arc<dyn Surroundings>,
    transport: Box<dyn ServerTransport>,
    rng: Rng,

    /// Number of the current tick; the first one is 1.
    tick: u32,
    /// Game time not yet used up by ticks.
    due: Duration,
    /// Time stamps of messages count from here.
    started: Instant,
    /// What happened to each connection and is not dealt with yet.
    waiting: Vec<VecDeque<ServerEvent>>,

    players: Vec<Option<Box<Player>>>,
    npcs: Vec<Npc>,
    /// The creatures that live here, whatever the map says.
    settled: Vec<&'static Creature>,
    items: Vec<WorldItem>,
    /// Placed blocks as characters feel them. A new one takes the first gap.
    blocks: Vec<Option<Block>>,
    swings: Vec<SwingOrder>,
    projectiles: Vec<Projectile>,
    events: Events,
    next_decal_id: u32,
    last_item_event: u32,
    snapshot_seq: u16,
    /// Weapons break placed blocks (C++ `ASCIICKER_DEBUG_BLOCK_BREAK`). Off as in C++; the game
    /// switches it on.
    pub break_blocks: bool,
    /// For so many ticks after joining and after each return nobody can hurt a player, and enemies
    /// do not come. It ends when the player attacks. 0 as in C++.
    pub protection: u32,
    /// Give solo players room when walking onto their companion.
    pub companion_spacing: bool,
    pub snow_run: bool,
}

impl Server {
    pub fn new(
        config: ServerConfig,
        map: MapData,
        surroundings: Arc<dyn Surroundings>,
        transport: Box<dyn ServerTransport>,
        rng: Rng,
    ) -> Self {
        let mut server = Self {
            config,
            map,
            surroundings,
            transport,
            rng,
            tick: 0,
            due: Duration::ZERO,
            started: Instant::now(),
            waiting: (0..MAX_PLAYERS).map(|_| VecDeque::new()).collect(),
            players: (0..MAX_PLAYERS).map(|_| None).collect(),
            npcs: Vec::new(),
            settled: Vec::new(),
            items: Vec::new(),
            blocks: Vec::new(),
            swings: Vec::new(),
            projectiles: Vec::new(),
            events: Events::default(),
            next_decal_id: 0,
            last_item_event: 0,
            snapshot_seq: 0,
            break_blocks: false,
            protection: 0,
            companion_spacing: false,
            snow_run: false,
        };
        server.create_npcs();
        server.create_items();
        server
    }

    /// Finds a place near the start for each of these creatures, now and whenever the world starts
    /// anew. To be called once, before the first tick.
    pub fn settle(&mut self, creatures: Vec<&'static Creature>) {
        self.settled = creatures;
        self.create_settled();
    }

    /// Runs the ticks that are due after `elapsed` more time.
    pub fn update(&mut self, elapsed: Duration) {
        const TICK: Duration = Duration::from_micros(TICK_US);
        self.due += elapsed.min(MAX_LAG);
        while self.due >= TICK {
            self.due -= TICK;
            self.tick();
        }
    }

    /// Runs exactly one tick.
    pub fn tick(&mut self) {
        self.tick += 1;
        self.events.clear();
        self.swings.clear();
        self.receive();
        for player in self.players.iter_mut().flatten() {
            if player.phase == Phase::Alive {
                player.resolve_input(self.tick, self.config.fly);
            }
        }
        for step in 0..STEPS_PER_TICK {
            self.step(step);
        }
        self.resolve_swings();
        self.land_projectiles();
        self.respawn_players();
        self.respawn_npcs();
        self.lift_bodies();
        self.remove_leavers();
        if self.players.iter().flatten().next().is_some() {
            self.think();
            self.resolve_swings();
            self.land_projectiles();
            self.refresh_presentations();
            self.send_events();
            self.send_snapshots();
        }
        self.transport.set_health(Health {
            ticking: true,
            connected_players: self.player_count(),
        });
    }

    /// Says goodbye to everybody and stops listening.
    pub fn shutdown(&mut self) {
        self.transport.shutdown();
    }

    /// Players in the world, dead or alive.
    pub fn player_count(&self) -> usize {
        self.players_in_world().count()
    }

    fn receive(&mut self) {
        while let Some(event) = self.transport.poll() {
            let slot = match event {
                ServerEvent::Connected { slot }
                | ServerEvent::Message { slot, .. }
                | ServerEvent::Disconnected { slot } => slot,
            };
            let waiting = &mut self.waiting[usize::from(slot)];
            let is_message = matches!(event, ServerEvent::Message { .. });
            if !is_message || waiting.len() < MAX_WAITING_PER_CLIENT {
                waiting.push_back(event);
            }
        }
        let mut left = MAX_EVENTS_PER_TICK;
        let mut events = Vec::new();
        for waiting in &mut self.waiting {
            let count = waiting.len().min(left);
            left -= count;
            events.extend(waiting.drain(..count));
        }
        for event in events {
            match event {
                ServerEvent::Connected { slot } => {
                    self.players[usize::from(slot)] = Some(Box::default());
                }
                ServerEvent::Message {
                    slot,
                    bytes,
                    received,
                } => {
                    let stamp = received.saturating_duration_since(self.started);
                    self.handle(slot, &bytes, stamp);
                }
                ServerEvent::Disconnected { slot } => match self.player_mut(slot) {
                    Some(player) => {
                        player.phase = Phase::Leaving;
                        player.is_disconnected = true;
                    }
                    // Already removed when the server closed the connection.
                    None => self.transport.release(slot),
                },
            }
        }
    }

    fn handle(&mut self, slot: u16, bytes: &[u8], stamp: Duration) {
        let message = match ClientMessage::decode(bytes) {
            Ok(message) => message,
            Err(_) => return self.refuse_old_join(slot, bytes),
        };
        match message {
            ClientMessage::Join(request) => self.join(slot, &request),
            ClientMessage::Move(input) => self.receive_move(slot, input),
            ClientMessage::Item(action) => self.act_on_item(slot, &action),
            ClientMessage::Swing { target, debug } => {
                self.swing(slot, debug.then_some(target), stamp);
            }
            ClientMessage::Talk(text) => self.talk(slot, text),
            ClientMessage::Ack(seq) => {
                if let Some(player) = self.player_mut(slot) {
                    player.view.acknowledge(seq);
                }
            }
            ClientMessage::NextSkin => self.next_skin(slot),
            // Probes are the business of the transport; respawning takes its time in any case.
            ClientMessage::LagProbe(_) | ClientMessage::Respawn(_) => {}
        }
    }

    fn step(&mut self, step: u32) {
        let blocks: Vec<Block> = self.blocks.iter().flatten().copied().collect();
        let tick_end = u64::from(self.tick) * TICK_US;
        let surroundings = self.surroundings.clone();
        let sphere = self.config.sphere;
        let world = StepWorld {
            map: &*surroundings,
            blocks: &blocks,
            sphere: sphere.as_ref(),
            water: WATER,
            time_us: tick_end - u64::from(STEPS_PER_TICK - 1 - step) * STEP_US,
        };
        for (slot, player) in self.players.iter_mut().enumerate() {
            let Some(player) = player else { continue };
            if player.phase == Phase::Alive {
                let body = &mut player.body;
                player.intent.ski &= self.config.skins.can_ski(&body.look)
                    && (!self.snow_run
                        || self.items.iter().any(|i| {
                            i.kind.id == crate::catalog::item_id::SKIS
                                && i.owner == Some(slot as u16)
                        }));
                let (input, mount) = (&player.intent, body.mount);
                match creatures::mounted(body.look.mount) {
                    Some(creature) => {
                        let gait = creature.ridden;
                        body.actor.step_creature(input, gait, mount, &world);
                    }
                    None => {
                        body.actor.step_player(input, mount, &world);
                    }
                }
                body.on_skis = body.actor.is_on_skis(input, mount);
                let [x, y, z] = body.actor.state.pos;
                player.terrain_z = terrain_height(&*surroundings, x, y, z);
            }
        }
        let mut players = self.players.iter().flatten();
        if players.clone().next().is_none() {
            return;
        }
        let is_anybody_there = players.any(|p| p.phase == Phase::Alive || p.is_in_rapture());
        for npc in self.npcs.iter_mut().filter(|npc| npc.is_alive()) {
            if npc.roaming.is_some() {
                npc.roam_step(is_anybody_there, &world);
            } else if is_anybody_there {
                let body = &mut npc.body;
                if npc.skier {
                    let input = movement::MoveInput {
                        force: [npc.force[0], npc.force[1], 0.0],
                        yaw: 0.0,
                        ski: true,
                        ..Default::default()
                    };
                    body.actor.step_player(&input, body.mount, &world);
                    body.on_skis = body.actor.is_on_skis(&input, body.mount);
                } else {
                    body.actor
                        .step_npc(npc.force, npc.facing, false, body.mount, &world);
                }
            } else {
                npc.force = [0.0; 2];
            }
        }
    }

    fn respawn_players(&mut self) {
        const HALF: u32 = timeline::RESPAWN_TICKS / 2;
        for slot in 0..MAX_PLAYERS as u16 {
            let tick = self.tick;
            let Some(player) = self.player_mut(slot) else {
                continue;
            };
            match player.phase {
                Phase::Dead if tick - player.body.death_tick >= HALF => {
                    player.phase = Phase::Respawning { since: tick };
                }
                Phase::Respawning { since } if tick - since >= HALF => self.revive(slot),
                _ => {}
            }
        }
    }

    /// The body of a dead player rises in the beam.
    fn lift_bodies(&mut self) {
        for player in self.players.iter_mut().flatten() {
            if matches!(player.phase, Phase::Dead | Phase::Respawning { .. }) {
                let elapsed = self.tick.saturating_sub(player.body.death_tick);
                player.body.actor.state.pos[2] = timeline::body_z(player.death_ground_z, elapsed);
            }
        }
    }

    fn remove_leavers(&mut self) {
        let mut has_anybody_left = false;
        for slot in 0..MAX_PLAYERS as u16 {
            if self.player(slot).is_some_and(|p| p.phase == Phase::Leaving) {
                self.remove_player(slot);
                has_anybody_left = true;
            }
        }
        if has_anybody_left && self.players.iter().all(Option::is_none) {
            self.reset_world();
        }
    }

    /// Without players the world starts anew.
    fn reset_world(&mut self) {
        self.npcs.clear();
        self.items.clear();
        self.blocks.clear();
        self.swings.clear();
        self.projectiles.clear();
        self.events.clear();
        self.last_item_event = 0;
        self.next_decal_id = 0;
        self.snapshot_seq = 0;
        self.create_npcs();
        self.create_items();
        self.create_settled();
    }

    fn refresh_presentations(&mut self) {
        for player in self.players.iter_mut().flatten() {
            player.refresh_presentation(self.tick);
        }
        for npc in self.npcs.iter_mut().filter(|npc| npc.is_active) {
            npc.refresh_presentation(self.tick);
        }
    }

    fn player(&self, slot: u16) -> Option<&Player> {
        self.players.get(usize::from(slot))?.as_deref()
    }

    fn player_mut(&mut self, slot: u16) -> Option<&mut Player> {
        self.players.get_mut(usize::from(slot))?.as_deref_mut()
    }

    /// Everybody who has joined, with their slots.
    fn players_in_world(&self) -> impl Iterator<Item = (u16, &Player)> {
        self.players
            .iter()
            .enumerate()
            .filter_map(|(slot, player)| Some((slot as u16, player.as_deref()?)))
            .filter(|(_, player)| player.is_in_world())
    }

    /// All placed blocks.
    fn standing_blocks(&self) -> impl Iterator<Item = Block> {
        self.blocks.iter().flatten().copied()
    }

    /// Raw height of the ground. Beside the map there is water.
    fn ground(&self, x: f32, y: f32, fallback: f32) -> f32 {
        terrain_height(&*self.surroundings, x, y, fallback)
    }

    fn close(&mut self, slot: u16, reason: &str) {
        self.transport.close(slot, close_code::POLICY, reason);
        if let Some(player) = self.player_mut(slot) {
            player.phase = Phase::Leaving;
        }
    }
}

fn terrain_height(map: &dyn Surroundings, x: f32, y: f32, fallback: f32) -> f32 {
    map.terrain_height(x, y)
        .unwrap_or_else(|| fallback.max(WATER))
}

/// Whether two positions are near enough in height, in raw heights.
fn is_level_with(a: [f32; 3], b: [f32; 3], most: f32) -> bool {
    (a[2] - b[2]).abs() <= most
}

fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

impl Player {
    /// A client that fell silent stands still.
    fn resolve_input(&mut self, tick: u32, fly: bool) {
        let missed_jump = std::mem::take(&mut self.missed_jump);
        match self.latest_input {
            Some((received, input)) if tick - received <= INPUT_LIFETIME => {
                self.intent = movement::MoveInput {
                    force: input.force(),
                    yaw: input.yaw(),
                    jump: missed_jump || input.flags & move_flags::JUMP != 0,
                    fly: fly && input.flags & move_flags::FLY != 0,
                    ski: input.flags & move_flags::SKI != 0,
                    ..Default::default()
                };
                self.applied_seq = input.seq;
            }
            _ => {
                self.latest_input = None;
                self.intent = movement::MoveInput {
                    yaw: self.intent.yaw,
                    ski: self.intent.ski,
                    ..Default::default()
                };
            }
        }
    }
}
