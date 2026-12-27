//! Carries messages between one server and its clients: over WebSocket, or in memory when both are
//! in the same program.

mod address;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod files;
#[cfg(not(target_arch = "wasm32"))]
mod frame;
#[cfg(not(target_arch = "wasm32"))]
mod http;
#[cfg(not(target_arch = "wasm32"))]
mod link;
mod memory;
#[cfg(not(target_arch = "wasm32"))]
mod ws_client;
#[cfg(not(target_arch = "wasm32"))]
mod ws_server;

use std::time::Duration;

use web_time::{Instant, SystemTime, UNIX_EPOCH};

pub use address::{InvalidAddress, ServerAddress};
#[cfg(target_arch = "wasm32")]
pub use browser::WsClient;
#[cfg(not(target_arch = "wasm32"))]
pub use link::Limits;
pub use memory::{MemoryClient, MemoryConnector, MemoryServer};
#[cfg(not(target_arch = "wasm32"))]
pub use ws_client::{WsClient, announced_map};
#[cfg(not(target_arch = "wasm32"))]
pub use ws_server::{WsServer, WsServerConfig};

use crate::protocol::{LagAnswer, LagProbe};

/// Unsent bytes a client may have before messages to it are dropped.
pub const OUTBOUND_LIMIT: usize = 262_144;
/// Above this, snapshots are dropped, so that rare events still get through.
const SNAPSHOT_LIMIT: usize = OUTBOUND_LIMIT * 3 / 4;
/// Room for the frame around a message.
const FRAME_OVERHEAD: usize = 14;
/// Unread messages a client may have at the server before more are dropped.
const INBOUND_LIMIT: usize = 64;
/// Largest message in general.
const MESSAGE_LIMIT: usize = 65_536;

pub mod close_code {
    pub const NORMAL: u16 = 1000;
    pub const GOING_AWAY: u16 = 1001;
    pub const POLICY: u16 = 1008;
    pub const INTERNAL: u16 = 1011;
    pub const TRY_AGAIN: u16 = 1013;
}

#[derive(Debug)]
pub enum ServerEvent {
    /// Somebody took the lowest free slot. The slot is the player id.
    Connected { slot: u16 },
    Message {
        slot: u16,
        bytes: Vec<u8>,
        received: Instant,
    },
    /// Comes exactly once after `Connected`, also after [`ServerTransport::close`].
    Disconnected { slot: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Dropped only when the buffer is full.
    Event,
    /// Dropped early; the next one makes up for it.
    Snapshot,
}

impl Delivery {
    /// Whether a message still fits a buffer with `waiting` bytes in it.
    fn fits(self, waiting: usize, size: usize) -> bool {
        waiting + size + FRAME_OVERHEAD <= OUTBOUND_LIMIT
            && (self == Self::Event || waiting <= SNAPSHOT_LIMIT)
    }
}

/// What `GET /health` tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Health {
    pub ticking: bool,
    pub connected_players: usize,
}

/// The server's end. Lag probes are answered here and never reach the caller.
pub trait ServerTransport: Send {
    /// The next event, if there is one.
    fn poll(&mut self) -> Option<ServerEvent>;
    /// False if the message was dropped.
    fn send(&mut self, slot: u16, message: Vec<u8>, delivery: Delivery) -> bool;
    /// Sends what is waiting, then ends the connection.
    fn close(&mut self, slot: u16, code: u16, reason: &str);
    /// After `Disconnected`: somebody else may have the slot.
    fn release(&mut self, slot: u16);
    /// Largest message this client can take. C++ native clients leave when they get a larger one.
    fn message_limit(&self, slot: u16) -> usize;
    fn set_health(&mut self, health: Health);
    /// Ends all connections because the server stops.
    fn shutdown(&mut self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    Connected,
    Message(Vec<u8>),
    /// The last event.
    Closed(Closed),
}

/// Why a client is not or no longer connected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Closed {
    #[error("The server is full.")]
    ServerFull,
    #[error("The server refused the connection: {0}")]
    Refused(String),
    #[error("The server cannot be reached: {0}")]
    Unreachable(String),
    #[error("The server ended the connection{}", why(*code, reason))]
    ByServer { code: u16, reason: String },
    #[error("The connection was lost: {0}")]
    Lost(String),
}

/// What a player is told about a close frame. 1005 stands for one without a code.
fn why(code: u16, reason: &str) -> String {
    match (code, reason) {
        (1005, "") => String::new(),
        (_, "") => format!(" (code {code})"),
        (_, reason) => format!(" ({code} {reason})"),
    }
}

/// The client's end.
pub trait ClientTransport: Send {
    /// The next event, if there is one.
    fn poll(&mut self) -> Option<ClientEvent>;
    /// False if there is no connection.
    fn send(&mut self, message: Vec<u8>) -> bool;
    fn close(&mut self);
}

/// Clocks for lag answers: microseconds since an arbitrary start, and since 1970.
struct Clock(Instant);

impl Clock {
    fn new() -> Self {
        Self(Instant::now())
    }

    fn now(&self) -> (u32, u64) {
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        (
            self.0.elapsed().as_micros() as u32,
            epoch.as_micros() as u64,
        )
    }

    /// The answer to a probe that has just arrived.
    fn answer(&self, probe: LagProbe) -> LagAnswer {
        let (now, epoch) = self.now();
        LagAnswer {
            stamp: probe.stamp,
            trace_seq: probe.trace_seq,
            client_send_us: probe.client_send_us,
            server_rx_us: now,
            server_enqueue_us: now,
            server_rx_epoch_us: epoch,
            server_enqueue_epoch_us: epoch,
            ..LagAnswer::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Closed;

    #[test]
    fn tells_why_the_server_ended_the_connection() {
        let told = |code, reason: &str| {
            let reason = reason.to_string();
            Closed::ByServer { code, reason }.to_string()
        };
        assert_eq!(told(1005, ""), "The server ended the connection");
        assert_eq!(
            told(1001, ""),
            "The server ended the connection (code 1001)"
        );
        assert_eq!(
            told(1008, "too many messages"),
            "The server ended the connection (1008 too many messages)"
        );
    }
}
