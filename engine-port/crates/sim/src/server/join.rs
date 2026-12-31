//! Coming, going and what a player does without touching anybody.

use super::player::{LookOrigin, MAX_HP, Phase, Player, is_newer};
use super::{Server, TICKS_PER_SECOND};
use crate::protocol::{
    Curvature, JoinRequest, MoveInput, PlayerJoined, RefuseReason, ServerMessage, item_change,
    move_flags, name_is_valid, normalize_name,
};
use crate::transport::Delivery;

/// Where players begin on a map that does not say it.
const START: [f32; 2] = [-2.8, -73.6];
const START_YAW: f32 = -57.4;
const START_FACING: f32 = 0.0;

const SKIN_COOLDOWN: u32 = TICKS_PER_SECOND / 4;
const MAX_NAME: usize = 30;

impl Server {
    pub(super) fn join(&mut self, slot: u16, request: &JoinRequest) {
        if self.player(slot).map(|p| p.phase) != Some(Phase::Connecting) {
            return;
        }
        if let Err(reason) = self.config.contract.check(request) {
            return self.refuse(slot, reason);
        }
        let name = normalize_name(&request.name);
        if !name_is_valid(&name) {
            return self.refuse(slot, RefuseReason::NameInvalid);
        }
        let is_taken = |(_, p): (u16, &Player)| p.phase != Phase::Leaving && p.name == name;
        if self.players_in_world().any(is_taken) {
            return self.refuse(slot, RefuseReason::NameDuplicate);
        }

        let mut player = Player {
            phase: Phase::Alive,
            name,
            safe_until: self.tick + self.protection,
            ..Player::default()
        };
        let skin = self.config.skins.requested(&request.skin);
        player.body.dress(skin, LookOrigin::Scene(None));
        let (pos, yaw, facing) = match &self.map.player_start {
            Some(start) => (start.pos, start.yaw, start.dir),
            None => {
                let [x, y] = START;
                ([x, y, self.ground(x, y, 0.0)], START_YAW, START_FACING)
            }
        };
        player.spawn = pos;
        player.terrain_z = self.ground(pos[0], pos[1], 0.0);
        player.intent.yaw = yaw;
        let state = &mut player.body.actor.state;
        state.pos = pos;
        state.yaw = yaw;
        state.facing = facing;
        player.refresh_presentation(self.tick);
        self.players[usize::from(slot)] = Some(Box::new(player));
        self.add_companion(slot, pos, yaw);
        if self.snow_run {
            self.spawn_skis(pos, yaw);
            self.spawn_skier(pos);
        }

        self.welcome(slot);
        self.introduce(slot);
    }

    /// Clients of other versions send joins of another size or kind.
    pub(super) fn refuse_old_join(&mut self, slot: u16, message: &[u8]) {
        let is_join = matches!(message.first(), Some(b'G' | b'J'));
        if is_join && self.player(slot).map(|p| p.phase) == Some(Phase::Connecting) {
            self.refuse(slot, RefuseReason::ContractVersion);
        }
    }

    fn refuse(&mut self, slot: u16, reason: RefuseReason) {
        let refusal = self.config.contract.refusal(reason).encode();
        self.transport.send(slot, refusal, Delivery::Event);
        self.close(slot, reason.close_text());
    }

    /// Tells a new player how the world is.
    fn welcome(&mut self, slot: u16) {
        let contract = &self.config.contract;
        let mut joined = contract.joined(self.config.max_players, slot);
        if let (Some(curvature), Some(sphere)) = (&mut joined.curvature, &self.config.sphere) {
            *curvature = Curvature {
                present: true,
                kind: 1,
                kappa: sphere.kappa(),
                anchor: sphere.anchor(),
            };
        }
        self.send(slot, &ServerMessage::Joined(Box::new(joined)));
        self.send_look(slot, slot);
        let others: Vec<u16> = self.others(slot);
        for other in others {
            self.send_introduction(slot, other);
        }
        for index in 0..self.items.len() {
            let item = &self.items[index];
            let kind = if item.owner.is_none() {
                item_change::DROP
            } else if item.slot != 0 {
                item_change::EQUIP_SET
            } else {
                item_change::OWNER_SET
            };
            let change = ServerMessage::ItemChange(self.item_change(item, kind));
            if self.send(slot, &change) {
                self.last_item_event += 1;
            }
        }
    }

    /// Tells the others about a new player.
    fn introduce(&mut self, slot: u16) {
        for other in self.others(slot) {
            self.send_introduction(other, slot);
        }
    }

    fn others(&self, slot: u16) -> Vec<u16> {
        let others = self.players_in_world().map(|(other, _)| other);
        others.filter(|&other| other != slot).collect()
    }

    fn send_introduction(&mut self, receiver: u16, slot: u16) {
        let Some(player) = self.player(slot) else {
            return;
        };
        let body = &player.body;
        let joined = PlayerJoined {
            id: slot,
            life: body.life as u8,
            mount: body.mount as u8,
            locomotion: body.presentation.locomotion as u8,
            combat: body.combat as u8,
            pos: body.pos(),
            dir: body.actor.state.facing,
            presentation_kind: body.presentation.kind,
            started_tick: body.presentation.started_tick,
            name: player.name.chars().take(MAX_NAME).collect(),
        };
        self.send(receiver, &ServerMessage::PlayerJoined(joined));
        self.send_look(receiver, slot);
    }

    pub(super) fn send(&mut self, slot: u16, message: &ServerMessage) -> bool {
        self.transport.send(slot, message.encode(), Delivery::Event)
    }

    pub(super) fn remove_player(&mut self, slot: u16) {
        let left = ServerMessage::PlayerLeft(slot);
        self.events.push(&left, Some(slot));
        self.release_items(slot);
        for player in self.players.iter_mut().flatten() {
            player.view.looks.remove(&slot);
        }
        for npc in &mut self.npcs {
            if npc.owner == Some(slot) {
                npc.is_active = false;
            }
        }
        let player = self.players[usize::from(slot)].take();
        if player.is_some_and(|player| player.is_disconnected) {
            self.transport.release(slot);
        }
    }

    pub(super) fn receive_move(&mut self, slot: u16, input: MoveInput) {
        let tick = self.tick;
        let Some(player) = self.player_mut(slot).filter(|p| p.phase == Phase::Alive) else {
            return;
        };
        if player
            .newest_seq
            .is_some_and(|last| !is_newer(input.seq, last))
        {
            return;
        }
        if player.offences.count_move(tick) {
            return self.close(slot, "rate_limit_exceeded");
        }
        player.newest_seq = Some(input.seq);
        if let Some((received, replaced)) = player.latest_input
            && received == tick
        {
            player.missed_jump |= replaced.flags & move_flags::JUMP != 0;
        }
        player.latest_input = Some((tick, input));
    }

    /// Changes to the next skin, unless the player wears or rides something.
    pub(super) fn next_skin(&mut self, slot: u16) {
        let tick = self.tick;
        let skins = self.config.skins;
        let Some(player) = self.player_mut(slot).filter(|p| p.phase == Phase::Alive) else {
            return;
        };
        let last = player.last_skin_change;
        let look = &player.body.look;
        if (last != 0 && tick - last < SKIN_COOLDOWN) || look.mount != 0 || !look.entries.is_empty()
        {
            return;
        }
        player.last_skin_change = tick;
        let next = skins.after(look.profile);
        player.body.dress(next, LookOrigin::Scene(None));
        player.refresh_presentation(tick);
    }

    /// Brings a dead player back at the start.
    pub(super) fn revive(&mut self, slot: u16) {
        let safe_until = self.tick + self.protection;
        let Some(player) = self.player_mut(slot) else {
            return;
        };
        player.phase = Phase::Alive;
        player.safe_until = safe_until;
        player.last_swing_at = None;
        let death_ground_z = player.death_ground_z;
        let body = &mut player.body;
        body.on_skis = false;
        body.actor.state.pos[2] = death_ground_z;
        body.actor.state.impulse = [0.0; 2];
        body.actor.depth = 0.0;
        body.hp = MAX_HP;
        body.death_tick = 0;
        body.mount = crate::movement::Mount::None;
        body.forget_swing();
        let [x, y, z] = body.pos();
        let terrain_z = self.ground(x, y, z);
        let skins = self.config.skins;
        self.release_items(slot);
        let Some(player) = self.player_mut(slot) else {
            return;
        };
        player.terrain_z = terrain_z;
        let skin = skins.profile(player.body.look.profile);
        let skin = skin.expect("players wear skins of this server");
        player.body.dress(skin, LookOrigin::Scene(None));
        player.body.teleport(player.spawn);
        let pos = player.spawn;
        let respawn = ServerMessage::Respawn { player: slot, pos };
        self.events.push(&respawn, None);
    }
}
