//! One player's session with a server: joining, the state the server reports, what the player asks
//! for, and joining again after a restart of the server.
//!
//! The server owns every position. The client only shows them smoothly; it does not predict.

mod smoothing;
mod world;

use std::sync::Mutex;

use crate::protocol::{
    ClientMessage, CollisionDebug, Contract, Damage, Decal, ItemAction, ItemChange, Joined,
    LagProbe, MAX_TALK, MoveInput, NOBODY, RefuseReason, ServerMessage, Swing, TICK_US,
    item_action, life, mount, move_flags, normalize_name, wrap_degrees,
};
use crate::transport::{ClientEvent, ClientTransport, Closed, close_code};

pub use smoothing::Pose;
pub use world::{Actor, WorldView};

const PROBE_INTERVAL_US: u64 = 100_000;
/// A probe without an answer is given up after this.
const PROBE_LIMIT_US: u64 = 500_000;
const RECONNECT_INTERVAL_US: u64 = 5_000_000;
pub const MAX_RECONNECTS: u32 = 24;
/// The camera keeps its own yaw this long after the player turned it.
const TURN_PAUSE_US: u64 = 200_000;
/// The server looks at the last message of each of its ticks only. When two come in one tick, the
/// first is lost, so a jump is in more than one. In the air the second does nothing.
const JUMP_MESSAGES: u8 = 2;
/// Smaller differences between the yaw of the camera and that of the server are left alone.
const YAW_TOLERANCE: f32 = 5.0;

/// Makes a connection; called again to reconnect.
pub type Connect = Box<dyn FnMut() -> Box<dyn ClientTransport> + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Connecting,
    /// The server accepted, but has not yet said where anybody is.
    Joined,
    Playing,
    /// The server is restarting; the attempt with this number is waited for or running.
    Reconnecting(u32),
    Ended(Ending),
}

/// Why a session is over. The text is for the player.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Ending {
    #[error("You left the game.")]
    Left,
    #[error("{}", explain(*reason))]
    Refused { reason: u8, version: u16 },
    #[error(transparent)]
    Closed(Closed),
}

fn explain(reason: u8) -> &'static str {
    RefuseReason::from_code(reason).map_or("The server refused to let you in.", |reason| {
        reason.explain()
    })
}

/// Something that happened, in the order in which it did.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// A new snapshot is in the [`WorldView`].
    Snapshot {
        tick: u32,
    },
    /// The camera must take over this yaw.
    Turned(f32),
    PlayerJoined {
        id: u16,
        name: String,
    },
    PlayerLeft {
        id: u16,
        name: String,
    },
    /// Also what the player says themself. The text is CP437.
    Said {
        id: u16,
        name: String,
        text: Vec<u8>,
        /// Where the speaker stands, if that is known.
        pos: Option<[f32; 3]>,
    },
    /// Already in the [`WorldView`].
    ItemChanged(ItemChange),
    /// Paint this on the terrain.
    Decal(Decal),
    Swing(Swing),
    /// With the place of the target.
    Damage(Damage, [f32; 3]),
    Died {
        dead: u16,
        killer: u16,
    },
    Respawned {
        player: u16,
        pos: [f32; 3],
    },
    CollisionDebug(Box<CollisionDebug>),
}

/// What the player wants to do right now.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Control {
    /// To the right, forward and up, from -1 to 1, relative to the yaw.
    pub force: [f32; 3],
    /// Degrees.
    pub yaw: f32,
    pub jump: bool,
    pub fly: bool,
    pub ski: bool,
}

pub struct ClientSession {
    connect: Connect,
    /// Only for `Sync`, so that a session can be read from several threads; never locked.
    transport: Mutex<Box<dyn ClientTransport>>,
    contract: Contract,
    name: String,
    skin: String,
    phase: Phase,
    joined: Option<Joined>,
    world: WorldView,
    news: Vec<News>,
    now_us: u64,
    /// When the next attempt to reconnect starts, if none is running.
    reconnect_at_us: Option<u64>,
    input: InputState,
    lag: LagState,
}

#[derive(Default)]
struct InputState {
    sent_at_us: Option<u64>,
    /// 0 before the first message.
    last_seq: u16,
    /// Messages that still have to ask for the jump.
    jump_messages: u8,
    yaw: Option<f32>,
    /// The yaw of the last message.
    sent_yaw: f32,
    turned_at_us: Option<u64>,
}

#[derive(Default)]
struct LagState {
    /// When the last probe left.
    sent_at_us: Option<u64>,
    is_waiting: bool,
    trace_seq: u32,
    milliseconds: u32,
}

impl ClientSession {
    /// Starts to connect. The skin is one of the names in the catalog, or empty.
    pub fn new(mut connect: Connect, contract: Contract, name: &str, skin: &str) -> Self {
        Self {
            transport: Mutex::new(connect()),
            connect,
            contract,
            name: normalize_name(name),
            skin: skin.to_owned(),
            phase: Phase::Connecting,
            joined: None,
            world: WorldView::default(),
            news: Vec::new(),
            now_us: 0,
            reconnect_at_us: None,
            input: InputState::default(),
            lag: LagState::default(),
        }
    }

    /// Takes what arrived and moves everybody on. Call it once per frame with a steady clock.
    pub fn update(&mut self, now_us: u64) {
        self.now_us = now_us;
        if self.reconnect_at_us.is_some_and(|time| time <= now_us) {
            self.reconnect_at_us = None;
            self.transport = Mutex::new((self.connect)());
        }
        while self.reconnect_at_us.is_none() && !matches!(self.phase, Phase::Ended(_)) {
            match self.transport().poll() {
                None => break,
                Some(ClientEvent::Connected) => {
                    let join = self.contract.join_request(&self.name, &self.skin);
                    self.send(ClientMessage::Join(Box::new(join)));
                }
                // Messages that make no sense are ignored, as in C++.
                Some(ClientEvent::Message(message)) => {
                    if let Ok(message) = ServerMessage::decode(&message) {
                        self.receive(message);
                    }
                }
                Some(ClientEvent::Closed(closed)) => self.connection_closed(closed),
            }
        }
        self.world.smooth(now_us);
        if self.phase == Phase::Playing {
            self.probe_lag();
        }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// What the server answered to the join.
    pub fn joined(&self) -> Option<&Joined> {
        self.joined.as_ref()
    }

    /// The name others see.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn id(&self) -> Option<u16> {
        self.joined.as_ref().map(|joined| joined.id)
    }

    pub fn world(&self) -> &WorldView {
        &self.world
    }

    /// The own character, from the first snapshot on.
    pub fn me(&self) -> Option<&Actor> {
        self.world.actor(self.id()?)
    }

    /// Items the player carries, by id.
    pub fn owned_items(&self) -> impl Iterator<Item = &ItemChange> {
        let id = self.id();
        self.world
            .items()
            .filter(move |item| Some(item.owner) == id)
    }

    /// Time a message takes to the server and back.
    pub fn lag_ms(&self) -> u32 {
        self.lag.milliseconds
    }

    /// Everything that happened since the last call.
    pub fn take_news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }

    /// Call it every frame after `update`; messages leave at the pace of the server. A jump is
    /// kept until they do.
    pub fn control(&mut self, control: Control) {
        // A bee rises with every one.
        let is_flying = self.me().is_some_and(|me| me.state.mount == mount::BEE);
        let input = &mut self.input;
        if input.yaw.is_some_and(|yaw| yaw != control.yaw) {
            input.turned_at_us = Some(self.now_us);
        }
        input.yaw = Some(control.yaw);
        if control.jump {
            input.jump_messages = if is_flying { 1 } else { JUMP_MESSAGES };
        }
        let is_due = input
            .sent_at_us
            .is_none_or(|sent| self.now_us.saturating_sub(sent) >= TICK_US);
        if self.phase != Phase::Playing || !is_due {
            return;
        }
        let mut flags = 0;
        if input.jump_messages > 0 {
            input.jump_messages -= 1;
            flags |= move_flags::JUMP;
        }
        if control.fly {
            flags |= move_flags::FLY;
        }
        if control.ski {
            flags |= move_flags::SKI;
        }
        input.sent_at_us = Some(self.now_us);
        // 0 means "nothing yet".
        input.last_seq = input.last_seq.checked_add(1).unwrap_or(1);
        input.sent_yaw = control.yaw;
        let message = MoveInput::new(control.force, control.yaw, flags, input.last_seq);
        self.send(ClientMessage::Move(message));
    }

    /// Swings the weapon; the server finds out who is hit.
    pub fn attack(&mut self) {
        self.send(ClientMessage::Swing {
            target: NOBODY,
            debug: false,
        });
    }

    /// Picks up an item that lies in the world.
    pub fn pick_up(&mut self, item_id: u16) {
        if self
            .world
            .item(item_id)
            .is_some_and(|item| item.owner == NOBODY || self.world.creature(item.owner).is_some())
        {
            self.act_on_item(item_action::PICKUP, item_id);
        }
    }

    /// Puts equipment on or takes it off.
    pub fn use_item(&mut self, item_id: u16) {
        self.act_on_item(item_action::USE, item_id);
    }

    pub fn drop_item(&mut self, item_id: u16) {
        self.act_on_item(item_action::DROP, item_id);
    }

    /// Sets a held block down in front of the character. Servers that let players fly put it
    /// `lift` higher.
    pub fn place_item(&mut self, item_id: u16, lift: f32) {
        let Some(me) = self.me() else {
            return;
        };
        let [x, y, z] = me.state.pos;
        self.send(ClientMessage::Item(ItemAction {
            kind: item_action::PLACE,
            item_id,
            pos: [x, y, z + lift],
        }));
    }

    pub fn next_skin(&mut self) {
        self.send(ClientMessage::NextSkin);
    }

    /// The text is CP437; what is over 255 bytes is cut off.
    pub fn say(&mut self, text: &[u8]) {
        let text = &text[..text.len().min(MAX_TALK)];
        // The server does not send it back to the speaker.
        if let Some(me) = self.me() {
            let news = News::Said {
                id: me.id,
                name: self.name.clone(),
                text: text.to_vec(),
                pos: Some(me.state.pos),
            };
            self.news.push(news);
            self.send(ClientMessage::Talk(text.to_vec()));
        }
    }

    pub fn leave(&mut self) {
        self.end(Ending::Left);
    }

    fn act_on_item(&mut self, kind: u8, item_id: u16) {
        self.send(ClientMessage::Item(ItemAction {
            kind,
            item_id,
            pos: [0.0; 3],
        }));
    }

    fn transport(&mut self) -> &mut dyn ClientTransport {
        self.transport
            .get_mut()
            .expect("it is never locked")
            .as_mut()
    }

    /// Without a connection messages are lost; the session learns of that from its events.
    fn send(&mut self, message: ClientMessage) {
        self.transport().send(message.encode());
    }

    fn end(&mut self, ending: Ending) {
        self.transport().close();
        self.reconnect_at_us = None;
        self.phase = Phase::Ended(ending);
    }

    fn connection_closed(&mut self, closed: Closed) {
        let attempt = match (&self.phase, &closed) {
            // While a server restarts it cannot be reached. The C++ page gives up then.
            (
                Phase::Reconnecting(attempt),
                Closed::Unreachable(_) | Closed::Lost(_) | Closed::Refused(_),
            ) => attempt + 1,
            (Phase::Reconnecting(attempt), Closed::ByServer { code, .. })
                if *code == close_code::GOING_AWAY =>
            {
                attempt + 1
            }
            (_, Closed::ByServer { code, .. }) if *code == close_code::GOING_AWAY => 1,
            _ => return self.end(Ending::Closed(closed)),
        };
        if attempt > MAX_RECONNECTS {
            return self.end(Ending::Closed(closed));
        }
        // It will be a new join: nothing carries over.
        self.phase = Phase::Reconnecting(attempt);
        self.joined = None;
        self.world = WorldView::default();
        self.input = InputState::default();
        self.lag = LagState::default();
        self.reconnect_at_us = Some(self.now_us + RECONNECT_INTERVAL_US);
    }

    fn receive(&mut self, message: ServerMessage) {
        match message {
            // Comes at any time: a name in use is noticed after the server accepted.
            ServerMessage::Refused { reason, version } => {
                self.end(Ending::Refused { reason, version });
            }
            ServerMessage::Joined(joined) => {
                self.phase = Phase::Joined;
                self.world = WorldView::new(joined.id, joined.max_players);
                self.world.set_name(joined.id, self.name.clone());
                self.joined = Some(*joined);
            }
            _ if self.joined.is_none() => {}
            ServerMessage::PlayerJoined(player) => {
                let (id, name) = (player.id, player.name.clone());
                if self.world.player_joined(player) {
                    self.news.push(News::PlayerJoined { id, name });
                }
            }
            ServerMessage::PlayerLeft(id) => {
                if let Some(name) = self.world.player_left(id) {
                    self.news.push(News::PlayerLeft { id, name });
                }
            }
            ServerMessage::Appearance(appearance) => self.world.set_appearance(appearance),
            ServerMessage::Snapshot(snapshot) => {
                let (seq, tick) = (snapshot.seq, snapshot.tick);
                if self.world.apply_snapshot(snapshot, self.now_us) {
                    self.send(ClientMessage::Ack(seq));
                    self.phase = Phase::Playing;
                    self.news.push(News::Snapshot { tick });
                    self.compare_yaw();
                }
            }
            ServerMessage::ItemChange(change) => {
                self.world.change_item(change);
                self.news.push(News::ItemChanged(change));
            }
            ServerMessage::Decal(decal) => self.news.push(News::Decal(decal)),
            ServerMessage::Swing(swing) => self.news.push(News::Swing(swing)),
            ServerMessage::Damage(damage) => {
                if let Some(target) = self.world.actor(damage.target) {
                    self.news.push(News::Damage(damage, target.state.pos));
                }
            }
            ServerMessage::Death { dead, killer } => {
                self.world.kill(dead);
                self.news.push(News::Died { dead, killer });
            }
            ServerMessage::Respawn { player, pos } => {
                self.news.push(News::Respawned { player, pos });
            }
            ServerMessage::Talk { player, text } => {
                if let Some(name) = self.world.name(player) {
                    self.news.push(News::Said {
                        id: player,
                        name: name.to_owned(),
                        text,
                        pos: self.world.actor(player).map(|actor| actor.state.pos),
                    });
                }
            }
            ServerMessage::LagAnswer(answer) => {
                let [low, middle, high] = answer.stamp;
                let sent = u32::from_le_bytes([low, middle, high, 0]);
                let passed = (self.now_us as u32).wrapping_sub(sent) & 0xFF_FFFF;
                self.lag.milliseconds = (passed + 500) / 1000;
                self.lag.is_waiting = false;
            }
            ServerMessage::CollisionDebug(debug) => self.news.push(News::CollisionDebug(debug)),
        }
    }

    /// The server may turn the player. Its yaw is only worth something once it has seen what the
    /// player did last, otherwise the camera would turn back.
    fn compare_yaw(&mut self) {
        let Some(state) = self.me().map(|me| me.state) else {
            return;
        };
        let input = &mut self.input;
        let is_turning = input
            .turned_at_us
            .is_some_and(|turned| self.now_us.saturating_sub(turned) < TURN_PAUSE_US);
        let is_sent = input.yaw == Some(input.sent_yaw);
        let is_answered =
            input.last_seq == 0 || is_sent && state.applied_input_seq == input.last_seq;
        let yaw = wrap_degrees(state.yaw);
        let is_different = input
            .yaw
            .is_none_or(|own| wrap_degrees(yaw - own).abs() > YAW_TOLERANCE);
        if !is_turning && is_answered && is_different && state.life != life::DEAD {
            input.yaw = Some(yaw);
            self.news.push(News::Turned(yaw));
        }
    }

    fn probe_lag(&mut self) {
        let lag = &mut self.lag;
        let interval = if lag.is_waiting {
            PROBE_LIMIT_US
        } else {
            PROBE_INTERVAL_US
        };
        if lag
            .sent_at_us
            .is_some_and(|sent| self.now_us.saturating_sub(sent) < interval)
        {
            return;
        }
        lag.sent_at_us = Some(self.now_us);
        lag.is_waiting = true;
        lag.trace_seq = lag.trace_seq.wrapping_add(1);
        let now = self.now_us as u32;
        let [low, middle, high, _] = now.to_le_bytes();
        let probe = LagProbe {
            stamp: [low, middle, high],
            trace_seq: lag.trace_seq,
            client_send_us: now,
        };
        self.send(ClientMessage::LagProbe(probe));
    }
}
