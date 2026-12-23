//! Tells every client in every tick where everybody is.

use super::npc::{self, Npc};
use super::player::{Body, MAX_HP, Player};
use super::{Server, distance_squared};
use crate::appearance::Life;
use crate::movement::Support;
use crate::protocol::{
    Appearance, AppearanceEntry, NPC_ID_BASE, S3Pose, ServerMessage, SnapshotEntity,
    appearance_type, snapshot_state, snapshot_type,
};
use crate::transport::Delivery;

/// Clients hear of NPCs up to this distance, and of all players.
const INTEREST_RADIUS: f32 = 200.0;
/// Bytes of a snapshot before its entities.
const SNAPSHOT_HEADER: usize = 12;

impl Server {
    pub(super) fn send_snapshots(&mut self) {
        self.snapshot_seq = self.snapshot_seq.wrapping_add(1);
        let players = self
            .players_in_world()
            .map(|(slot, player)| player_entity(slot, player, self.tick));
        let npcs = self
            .npcs
            .iter()
            .enumerate()
            .filter(|(_, npc)| npc.is_active);
        let npcs = npcs.map(|(index, npc)| npc_entity(NPC_ID_BASE + index as u16, npc, self.tick));
        let entities: Vec<SnapshotEntity> = players.chain(npcs).collect();

        let receivers: Vec<u16> = self.players_in_world().map(|(slot, _)| slot).collect();
        for slot in receivers {
            self.send_snapshot(slot, &entities);
        }
    }

    fn send_snapshot(&mut self, slot: u16, entities: &[SnapshotEntity]) {
        let Some(player) = self.player(slot) else {
            return;
        };
        let pos = player.body.pos();
        let distance = |entity: &SnapshotEntity| distance_squared(entity.pos, pos);
        let is_visible = |entity: &&SnapshotEntity| {
            entity.id < NPC_ID_BASE || distance(entity) <= INTEREST_RADIUS * INTEREST_RADIUS
        };
        let mut seen: Vec<SnapshotEntity> = entities.iter().filter(is_visible).copied().collect();

        // C++ sends too many to its own native clients, which leave then.
        let entity_size = self.config.contract.wire.entity_size();
        let room = (self.transport.message_limit(slot) - SNAPSHOT_HEADER) / entity_size;
        if seen.len() > room {
            seen.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            seen.truncate(room);
            seen.sort_by_key(|entity| entity.id);
        }
        let ids: Vec<u16> = seen.iter().map(|entity| entity.id).collect();
        let view = &player.view;
        let gone = view.visible.iter().filter(|id| !ids.contains(id));
        let gone: Vec<SnapshotEntity> = gone
            .map(|&id| SnapshotEntity {
                id,
                entity_type: entity_type(id),
                state_flags: snapshot_state::REMOVE,
                last_tick: self.tick,
                ..SnapshotEntity::default()
            })
            .collect();
        let is_full = !view.knows_anything() || seen.len() + gone.len() > room;
        if !is_full {
            seen.extend(gone);
        }

        // Without its look a client could not draw an entity.
        if !ids.iter().all(|&id| self.send_look(slot, id)) {
            return;
        }
        let contract = &self.config.contract;
        let snapshot = contract.snapshot(is_full, self.snapshot_seq, self.tick, seen);
        let message = ServerMessage::Snapshot(snapshot).encode();
        if self.transport.send(slot, message, Delivery::Snapshot) {
            let (seq, tick) = (self.snapshot_seq, self.tick);
            if let Some(player) = self.player_mut(slot) {
                player.view.remember(seq, tick, ids);
            }
        }
    }

    /// Sends the look of an entity if it has changed. False if it could not be sent.
    pub(super) fn send_look(&mut self, receiver: u16, id: u16) -> bool {
        let body = match id.checked_sub(NPC_ID_BASE) {
            None => self.player(id).map(|player| &player.body),
            Some(index) => self.npcs.get(usize::from(index)).map(|npc| &npc.body),
        };
        let (Some(body), Some(player)) = (body, self.player(receiver)) else {
            return true;
        };
        let look = appearance(id, body);
        if player.view.looks.get(&id) == Some(&look) {
            return true;
        }
        let is_sent = self.send(receiver, &ServerMessage::Appearance(look.clone()));
        if is_sent && let Some(player) = self.player_mut(receiver) {
            player.view.looks.insert(id, look);
        }
        is_sent
    }
}

fn entity_type(id: u16) -> u8 {
    if id < NPC_ID_BASE {
        snapshot_type::PLAYER
    } else {
        snapshot_type::NPC
    }
}

fn entity(id: u16, body: &Body, max_hp: i16, tick: u32) -> SnapshotEntity {
    let state = &body.actor.state;
    SnapshotEntity {
        id,
        entity_type: entity_type(id),
        life: body.life as u8,
        mount: body.mount as u8,
        locomotion: body.presentation.locomotion as u8,
        combat: body.combat as u8,
        presentation_kind: body.presentation.kind,
        state_flags: if body.life == Life::Alive {
            snapshot_state::ALIVE
        } else {
            0
        },
        pos: state.pos,
        dir: state.facing,
        hp: body.hp,
        max_hp,
        last_tick: tick,
        started_tick: body.presentation.started_tick,
        vel: state.vel,
        s3_pose: state.sphere.as_ref().map(|pose| S3Pose {
            ground: pose.ground,
            east: pose.east,
        }),
        ..SnapshotEntity::default()
    }
}

fn player_entity(slot: u16, player: &Player, tick: u32) -> SnapshotEntity {
    let body = &player.body;
    let state = &body.actor.state;
    let mut entity = SnapshotEntity {
        applied_input_seq: player.applied_seq,
        yaw: state.yaw,
        slope: state.slope,
        accum_contact: state.contact,
        knockback: state.impulse,
        terrain_z: player.terrain_z,
        ..entity(slot, body, MAX_HP, tick)
    };
    if state.is_grounded() {
        entity.state_flags |= snapshot_state::GROUNDED;
    }
    if let Some(Support { source, z, block }) = body.actor.support {
        entity.support_source = source as u8;
        entity.support_z = z;
        entity.support_item = block.unwrap_or(0);
        entity.support_valid = true;
    }
    entity
}

fn npc_entity(id: u16, npc: &Npc, tick: u32) -> SnapshotEntity {
    let mut entity = SnapshotEntity {
        yaw: npc.body.actor.state.facing,
        ..entity(id, &npc.body, npc::MAX_HP, tick)
    };
    if npc.is_walking() {
        entity.state_flags |= snapshot_state::NPC_NEEDS_PHYSICS;
    }
    entity
}

fn appearance(id: u16, body: &Body) -> Appearance {
    let look = &body.look;
    let key = look.subject_key.split(|&byte| byte == 0).next();
    Appearance {
        entity_type: if id < NPC_ID_BASE {
            appearance_type::PLAYER
        } else {
            appearance_type::NPC
        },
        entity_id: id,
        revision: look.revision,
        version: look.contract_version,
        profile: look.profile,
        skin: look.skin,
        mount: look.mount,
        variation: look.variation,
        rig: look.rig,
        source: look.source_kind,
        projection: look.projection_kind,
        subject: look.subject_kind,
        subject_key: String::from_utf8_lossy(key.unwrap_or_default()).into_owned(),
        entries: look
            .entries
            .iter()
            .map(|entry| AppearanceEntry {
                slot: entry.slot,
                item: entry.item,
                style: entry.style,
                flags: entry.flags,
            })
            .collect(),
    }
}
