//! What happens in a tick, told to everybody at its end.

use super::Server;
use crate::protocol::{Decal, ServerMessage};
use crate::transport::Delivery;

const MAX_EVENTS: usize = 512;
const MAX_BYTES: usize = 32_768;
const ITEM_CHANGE_SIZE: usize = 34;

/// Material of a decal that looks like blood.
const BLOOD: u8 = 5;

struct Event {
    message: Vec<u8>,
    /// This player does not get it.
    except: Option<u16>,
}

#[derive(Default)]
pub(super) struct Events {
    queue: Vec<Event>,
    bytes: usize,
}

impl Events {
    pub fn clear(&mut self) {
        self.queue.clear();
        self.bytes = 0;
    }

    /// False if there is no room.
    pub fn push(&mut self, message: &ServerMessage, except: Option<u16>) -> bool {
        let message = message.encode();
        let fits = self.queue.len() < MAX_EVENTS && self.bytes + message.len() <= MAX_BYTES;
        if fits {
            self.bytes += message.len();
            self.queue.push(Event { message, except });
        }
        fits
    }

    pub fn has_room_for_items(&self, count: usize) -> bool {
        self.queue.len() + count <= MAX_EVENTS
            && self.bytes + count * ITEM_CHANGE_SIZE <= MAX_BYTES
    }
}

impl Server {
    pub(super) fn send_events(&mut self) {
        let receivers: Vec<u16> = self.players_in_world().map(|(slot, _)| slot).collect();
        for Event { message, except } in &self.events.queue {
            for &slot in receivers.iter().filter(|&&slot| Some(slot) != *except) {
                self.transport.send(slot, message.clone(), Delivery::Event);
            }
        }
    }

    pub(super) fn add_blood(&mut self, x: f32, y: f32, radius: f32) {
        let decal = Decal {
            material: BLOOD,
            event_id: self.next_decal_id,
            tick: self.tick,
            x,
            y,
            radius,
        };
        self.next_decal_id = self.next_decal_id.wrapping_add(1);
        self.events.push(&ServerMessage::Decal(decal), None);
    }

    pub(super) fn talk(&mut self, slot: u16, text: Vec<u8>) {
        if self.is_in_world(slot) {
            let message = ServerMessage::Talk { player: slot, text };
            self.events.push(&message, Some(slot));
        }
    }

    pub(super) fn is_in_world(&self, slot: u16) -> bool {
        self.players_in_world().any(|(s, _)| s == slot)
    }
}
