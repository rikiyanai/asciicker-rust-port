use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use web_time::Instant;

use super::{
    ClientEvent, ClientTransport, Clock, Closed, Delivery, Health, INBOUND_LIMIT, MESSAGE_LIMIT,
    ServerEvent, ServerTransport, close_code,
};
use crate::protocol::{ClientMessage, MAX_PLAYERS, ServerMessage};

/// A server for clients in the same program, with the limits of the one over WebSocket.
pub struct MemoryServer {
    hub: Arc<Hub>,
}

/// Makes clients of a [`MemoryServer`].
#[derive(Clone)]
pub struct MemoryConnector {
    hub: Arc<Hub>,
}

pub struct MemoryClient {
    hub: Arc<Hub>,
    /// Which connection of the hub this is.
    connection: Option<usize>,
    refused: bool,
}

struct Hub {
    clock: Clock,
    state: Mutex<State>,
}

struct State {
    stopped: bool,
    slots: Vec<SlotState>,
    /// Every connection ever made; the outbox outlives the slot.
    outboxes: Vec<Outbox>,
    events: VecDeque<ServerEvent>,
}

#[derive(Default, Clone)]
struct SlotState {
    taken: bool,
    /// Index of the outbox while the connection lasts.
    connection: Option<usize>,
    unread: usize,
}

#[derive(Default)]
struct Outbox {
    slot: usize,
    waiting: VecDeque<ClientEvent>,
    bytes: usize,
}

impl MemoryServer {
    pub fn new(max_players: usize) -> Self {
        let slots = max_players.clamp(1, MAX_PLAYERS);
        Self {
            hub: Arc::new(Hub {
                clock: Clock::new(),
                state: Mutex::new(State {
                    stopped: false,
                    slots: vec![SlotState::default(); slots],
                    outboxes: Vec::new(),
                    events: VecDeque::new(),
                }),
            }),
        }
    }

    pub fn connector(&self) -> MemoryConnector {
        MemoryConnector {
            hub: self.hub.clone(),
        }
    }
}

impl MemoryConnector {
    pub fn connect(&self) -> MemoryClient {
        let mut state = self.hub.lock();
        let free = state.slots.iter().position(|slot| !slot.taken);
        let connection = free.filter(|_| !state.stopped).map(|slot| {
            let connection = state.outboxes.len();
            state.outboxes.push(Outbox {
                slot,
                waiting: [ClientEvent::Connected].into(),
                bytes: 0,
            });
            state.slots[slot] = SlotState {
                taken: true,
                connection: Some(connection),
                unread: 0,
            };
            state
                .events
                .push_back(ServerEvent::Connected { slot: slot as u16 });
            connection
        });
        MemoryClient {
            hub: self.hub.clone(),
            connection,
            refused: connection.is_none(),
        }
    }
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no panics with the lock")
    }
}

impl State {
    fn outbox(&mut self, slot: u16) -> Option<&mut Outbox> {
        let connection = self.slots.get(usize::from(slot))?.connection?;
        self.outboxes.get_mut(connection)
    }

    fn end(&mut self, slot: usize, closed: Closed) {
        if let Some(connection) = self.slots[slot].connection.take() {
            let outbox = &mut self.outboxes[connection];
            outbox.waiting.push_back(ClientEvent::Closed(closed));
            self.events
                .push_back(ServerEvent::Disconnected { slot: slot as u16 });
        }
    }
}

impl ServerTransport for MemoryServer {
    fn poll(&mut self) -> Option<ServerEvent> {
        let mut state = self.hub.lock();
        let event = state.events.pop_front()?;
        if let ServerEvent::Message { slot, .. } = &event {
            state.slots[usize::from(*slot)].unread -= 1;
        }
        Some(event)
    }

    fn send(&mut self, slot: u16, message: Vec<u8>, delivery: Delivery) -> bool {
        match self.hub.lock().outbox(slot) {
            Some(outbox) if delivery.fits(outbox.bytes, message.len()) => {
                outbox.bytes += message.len();
                outbox.waiting.push_back(ClientEvent::Message(message));
                true
            }
            _ => false,
        }
    }

    fn close(&mut self, slot: u16, code: u16, reason: &str) {
        let reason = reason.to_owned();
        let mut state = self.hub.lock();
        if usize::from(slot) < state.slots.len() {
            state.end(slot.into(), Closed::ByServer { code, reason });
        }
    }

    fn release(&mut self, slot: u16) {
        if let Some(slot) = self.hub.lock().slots.get_mut(usize::from(slot)) {
            slot.taken = slot.connection.is_some();
        }
    }

    fn message_limit(&self, _slot: u16) -> usize {
        MESSAGE_LIMIT
    }

    fn set_health(&mut self, _health: Health) {}

    fn shutdown(&mut self) {
        let mut state = self.hub.lock();
        state.stopped = true;
        for slot in 0..state.slots.len() {
            let reason = "server_shutdown".to_owned();
            let code = close_code::GOING_AWAY;
            state.end(slot, Closed::ByServer { code, reason });
        }
    }
}

impl Drop for MemoryServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl ClientTransport for MemoryClient {
    fn poll(&mut self) -> Option<ClientEvent> {
        if std::mem::take(&mut self.refused) {
            return Some(ClientEvent::Closed(Closed::ServerFull));
        }
        let mut state = self.hub.lock();
        let outbox = &mut state.outboxes[self.connection?];
        let event = outbox.waiting.pop_front()?;
        if let ClientEvent::Message(message) = &event {
            outbox.bytes -= message.len();
        }
        Some(event)
    }

    fn send(&mut self, message: Vec<u8>) -> bool {
        let Some(connection) = self.connection else {
            return false;
        };
        let mut state = self.hub.lock();
        let slot = state.outboxes[connection].slot;
        if state.slots[slot].connection != self.connection {
            return false;
        }
        if let Ok(ClientMessage::LagProbe(probe)) = ClientMessage::decode(&message) {
            let answer = ServerMessage::LagAnswer(self.hub.clock.answer(probe)).encode();
            let outbox = &mut state.outboxes[connection];
            outbox.bytes += answer.len();
            outbox.waiting.push_back(ClientEvent::Message(answer));
        } else if state.slots[slot].unread < INBOUND_LIMIT {
            state.slots[slot].unread += 1;
            state.events.push_back(ServerEvent::Message {
                slot: slot as u16,
                bytes: message,
                received: Instant::now(),
            });
        }
        true
    }

    fn close(&mut self) {
        if let Some(connection) = self.connection {
            let mut state = self.hub.lock();
            let slot = state.outboxes[connection].slot;
            if state.slots[slot].connection == self.connection {
                state.end(slot, Closed::Lost("it was closed".into()));
            }
        }
    }
}

impl Drop for MemoryClient {
    fn drop(&mut self) {
        self.close();
    }
}
