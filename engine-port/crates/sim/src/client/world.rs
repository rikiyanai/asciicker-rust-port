//! What the server told about the world: who is there, how they look, and where the items are.

use std::collections::BTreeMap;

use super::smoothing::{OwnTrack, Pose, RemoteTrack, distance_squared};
use crate::catalog::profile_id;
use crate::creatures::{self, Creature};
use crate::protocol::{
    Appearance, ItemChange, NOBODY, PlayerJoined, Snapshot, SnapshotEntity, appearance_type,
    combat, item_change, life, locomotion, mount, presentation, snapshot_state, snapshot_type,
};

const LIMIT_XY: f32 = 20_000.0;
const LIMIT_Z: f32 = 100_000.0;
/// See [`is_stale_origin`].
const STALE_DISTANCE: f32 = 2048.0;

#[derive(Debug, Clone)]
pub struct Actor {
    pub id: u16,
    /// As in the last snapshot.
    pub state: SnapshotEntity,
    /// Where to draw it now.
    pub shown: Pose,
    track: Track,
}

#[derive(Debug, Clone)]
enum Track {
    Own(OwnTrack),
    /// Other players and creatures.
    Other(RemoteTrack),
}

#[derive(Debug, Default)]
pub struct WorldView {
    own_id: u16,
    max_players: u16,
    actors: BTreeMap<u16, Actor>,
    names: BTreeMap<u16, String>,
    appearances: BTreeMap<u16, Appearance>,
    items: BTreeMap<u16, ItemChange>,
    /// Sequence number and tick of the last snapshot.
    latest: Option<(u16, u32)>,
}

impl WorldView {
    pub(super) fn new(own_id: u16, max_players: u8) -> Self {
        Self {
            own_id,
            max_players: max_players.into(),
            ..Self::default()
        }
    }

    pub fn actor(&self, id: u16) -> Option<&Actor> {
        self.actors.get(&id)
    }

    /// Players, the own character included, and creatures, by id.
    pub fn actors(&self) -> impl Iterator<Item = &Actor> {
        self.actors.values()
    }

    /// Whether the id belongs to a player and not to a creature.
    pub fn is_player(&self, id: u16) -> bool {
        id < self.max_players
    }

    /// Whether the id belongs to somebody's companion or to a creature to ride, whom nobody can
    /// hit.
    pub fn is_tame(&self, id: u16) -> bool {
        let look = self.appearance(id);
        let is_companion = look.is_some_and(|look| look.profile == profile_id::GROMIT);
        !self.is_player(id) && is_companion || self.creature(id).is_some()
    }

    /// What roams under this id, if it is a tame creature that nobody rides.
    pub fn creature(&self, id: u16) -> Option<&'static Creature> {
        let look = self.appearance(id).filter(|_| !self.is_player(id))?;
        creatures::with_skin(look.skin).filter(|creature| creature.skin == look.skin)
    }

    /// Items that players can pick up, with their places. The item of a creature that nobody rides
    /// is where the creature is.
    pub fn free_items(&self) -> impl Iterator<Item = (&ItemChange, [f32; 3])> {
        self.items.values().filter_map(|item| {
            if item.owner == NOBODY {
                return Some((item, item.pos));
            }
            self.creature(item.owner)?;
            Some((item, self.actor(item.owner)?.state.pos))
        })
    }

    /// Players have names, creatures have none.
    pub fn name(&self, id: u16) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    /// What was last told about somebody's looks; also for creatures that are out of sight.
    pub fn appearance(&self, id: u16) -> Option<&Appearance> {
        self.appearances.get(&id)
    }

    pub fn item(&self, id: u16) -> Option<&ItemChange> {
        self.items.get(&id)
    }

    /// The state of every item as of its last change, by id.
    pub fn items(&self) -> impl Iterator<Item = &ItemChange> {
        self.items.values()
    }

    /// Tick of the last snapshot, the clock of all animations.
    pub fn tick(&self) -> u32 {
        self.latest.map_or(0, |(_, tick)| tick)
    }

    pub(super) fn set_name(&mut self, id: u16, name: String) {
        self.names.insert(id, name);
    }

    pub(super) fn smooth(&mut self, now_us: u64) {
        // The own character first: the view moves with it, and all others keep its time.
        let mut shown_us = now_us;
        for actor in self.actors.values_mut() {
            if let Track::Own(track) = &mut actor.track {
                actor.shown = track.sample(now_us);
                shown_us = track.shown_us().unwrap_or(now_us);
            }
        }
        for actor in self.actors.values_mut() {
            if let Track::Other(track) = &actor.track {
                actor.shown = track.sample(shown_us);
            }
        }
    }

    /// False if the message makes no sense.
    pub(super) fn player_joined(&mut self, player: PlayerJoined) -> bool {
        let state = SnapshotEntity {
            id: player.id,
            entity_type: snapshot_type::PLAYER,
            life: player.life,
            mount: player.mount,
            locomotion: player.locomotion,
            combat: player.combat,
            presentation_kind: player.presentation_kind,
            started_tick: player.started_tick,
            pos: player.pos,
            dir: player.dir,
            ..SnapshotEntity::default()
        };
        if !self.is_player(player.id) || player.id == self.own_id || !is_sane(&state) {
            return false;
        }
        self.forget_player(player.id);
        self.names.insert(player.id, player.name);
        if is_known(&state) {
            self.actors.insert(player.id, self.new_actor(state));
        }
        true
    }

    /// Returns the name, if there was such a player.
    pub(super) fn player_left(&mut self, id: u16) -> Option<String> {
        if id == self.own_id || !self.is_player(id) {
            return None;
        }
        self.forget_player(id)
    }

    fn forget_player(&mut self, id: u16) -> Option<String> {
        self.actors.remove(&id);
        self.appearances.remove(&id);
        self.names.remove(&id)
    }

    pub(super) fn set_appearance(&mut self, appearance: Appearance) {
        let id = appearance.entity_id;
        let is_player = appearance.entity_type == appearance_type::PLAYER;
        if is_player != self.is_player(id) {
            return;
        }
        if is_player {
            self.name_unknown_player(id);
        }
        self.appearances.insert(id, appearance);
    }

    fn name_unknown_player(&mut self, id: u16) {
        self.names.entry(id).or_insert_with(|| format!("P{id}"));
    }

    /// Items that are gone for good are forgotten.
    pub(super) fn change_item(&mut self, change: ItemChange) {
        match change.kind {
            _ if change.item_id == NOBODY => {}
            item_change::CONSUME | item_change::REMOVE => {
                self.items.remove(&change.item_id);
            }
            _ => {
                self.items.insert(change.item_id, change);
            }
        }
    }

    /// Death is announced before the snapshot that shows it.
    pub(super) fn kill(&mut self, id: u16) {
        let tick = self.tick();
        if !self.is_player(id) {
            return;
        }
        if let Some(actor) = self.actors.get_mut(&id) {
            actor.state.hp = 0;
            actor.state.life = life::DEAD;
            actor.state.combat = combat::NONE;
            if actor.state.presentation_kind != presentation::DEATH {
                actor.state.presentation_kind = presentation::DEATH;
                actor.state.started_tick = tick;
            }
            if let Track::Other(track) = &mut actor.track {
                track.set_life(life::DEAD);
            }
        }
    }

    /// False if the snapshot is older than the last one.
    pub(super) fn apply_snapshot(&mut self, snapshot: Snapshot, now_us: u64) -> bool {
        if self.latest.is_some_and(|(seq, tick)| {
            // Sequence numbers start again at 0.
            let ahead = snapshot.seq.wrapping_sub(seq);
            !(1..0x8000).contains(&ahead) || snapshot.tick <= tick
        }) {
            return false;
        }
        self.latest = Some((snapshot.seq, snapshot.tick));
        if snapshot.full {
            let own_id = self.own_id;
            let is_listed = |id| snapshot.entities.iter().any(|entity| entity.id == id);
            let gone: Vec<u16> = self
                .actors
                .keys()
                .copied()
                .chain(self.names.keys().copied())
                .filter(|id| *id != own_id && !is_listed(*id))
                .collect();
            for id in gone {
                self.remove(id);
            }
        }
        for state in snapshot.entities {
            let id = state.id;
            if state.state_flags & snapshot_state::REMOVE != 0 {
                if id != self.own_id {
                    self.remove(id);
                }
                continue;
            }
            if !is_known(&state) || !is_sane(&state) {
                continue;
            }
            if self.is_player(id) {
                self.name_unknown_player(id);
            }
            let mut actor = match self.actors.remove(&id) {
                Some(actor) if is_stale_origin(actor.state.pos, state.pos) => {
                    self.actors.insert(id, actor);
                    continue;
                }
                Some(actor) => actor,
                None => self.new_actor(state),
            };
            actor.state = state;
            match &mut actor.track {
                Track::Own(track) => track.push(pose(&state), state.life, snapshot.tick, now_us),
                Track::Other(track) => track.push(pose(&state), state.life, snapshot.tick, now_us),
            }
            self.actors.insert(id, actor);
        }
        true
    }

    /// Looks of creatures are kept, because the server does not send them again.
    fn remove(&mut self, id: u16) {
        if self.is_player(id) {
            self.forget_player(id);
        } else {
            self.actors.remove(&id);
        }
    }

    fn new_actor(&self, state: SnapshotEntity) -> Actor {
        let track = if state.id == self.own_id {
            Track::Own(OwnTrack::default())
        } else {
            let mut track = RemoteTrack::default();
            track.place(pose(&state), state.life);
            Track::Other(track)
        };
        Actor {
            id: state.id,
            state,
            shown: pose(&state),
            track,
        }
    }
}

fn pose(state: &SnapshotEntity) -> Pose {
    Pose {
        pos: state.pos,
        dir: state.dir,
    }
}

/// Entities with values this port does not know are skipped, as in C++.
fn is_known(state: &SnapshotEntity) -> bool {
    state.life <= life::DEAD
        && state.mount <= mount::BEE
        && state.locomotion <= locomotion::AIRBORNE
        && state.combat <= combat::ATTACKING
        && matches!(
            state.presentation_kind,
            presentation::IDLE_WALK
                | presentation::ATTACK
                | presentation::DEATH
                | presentation::SKI
                | presentation::SKI_ATTACK
        )
}

fn is_sane(state: &SnapshotEntity) -> bool {
    let [x, y, z] = state.pos;
    state.dir.is_finite() && x.abs() <= LIMIT_XY && y.abs() <= LIMIT_XY && z.abs() <= LIMIT_Z
}

/// A pose near the origin right after one high up and far away is that of a body which the server
/// has not placed yet.
fn is_stale_origin(current: [f32; 3], next: [f32; 3]) -> bool {
    let [x, y, z] = next.map(f32::abs);
    distance_squared(current, next) > STALE_DISTANCE * STALE_DISTANCE
        && (x < 64.0 && y < 64.0 && z < 1024.0)
        && current[2].abs() > STALE_DISTANCE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{TICK_US, WireLayout};

    /// The view moves with the own character. Who walks beside it must not tremble in the view when
    /// pictures come late.
    #[test]
    fn who_walks_beside_the_own_character_keeps_its_place_in_the_view() {
        let mut world = WorldView::new(1, 8);
        let start = 1_000_000;
        let mut tick = 0;
        let mut least_most = [f32::MAX, f32::MIN];
        for frame in 1..720_u64 {
            let late = if frame % 7 == 0 { 8_000 } else { 0 };
            let now = start + frame * 1_000_000 / 60 + late;
            while start + u64::from(tick) * TICK_US <= now {
                let entities = [1, 2].map(|id| SnapshotEntity {
                    id,
                    entity_type: snapshot_type::PLAYER,
                    life: life::ALIVE,
                    presentation_kind: presentation::IDLE_WALK,
                    pos: [tick as f32, 0.0, 0.0],
                    ..SnapshotEntity::default()
                });
                world.apply_snapshot(
                    Snapshot {
                        full: true,
                        wire: WireLayout::default(),
                        seq: tick as u16,
                        tick,
                        entities: entities.to_vec(),
                    },
                    now,
                );
                tick += 1;
            }
            world.smooth(now);
            if frame > 120 {
                let [own, other] = [1, 2].map(|id| world.actor(id).unwrap().shown.pos[0]);
                least_most = [
                    least_most[0].min(own - other),
                    least_most[1].max(own - other),
                ];
            }
        }
        // As a part of the way of one tick. By the clock of the page it would be a fifth.
        let [least, most] = least_most;
        assert!(most - least < 0.05, "{least} to {most}");
    }
}
