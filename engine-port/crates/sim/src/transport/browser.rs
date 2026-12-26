//! The client's end over the WebSocket of a browser, which does handshake, pings and frames.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};
use web_time::Instant;

use super::{ClientEvent, ClientTransport, Closed, ServerAddress, close_code};

const CONNECT_LIMIT: Duration = Duration::from_secs(8);
/// What browsers report when there was no close frame.
const ABNORMAL: u16 = 1006;

thread_local! {
    /// Transports can be sent to other threads, objects of the browser cannot.
    static SOCKETS: RefCell<HashMap<u32, Socket>> = RefCell::default();
}

struct Socket {
    socket: WebSocket,
    _on_open: Closure<dyn FnMut()>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close_with_code(close_code::NORMAL);
    }
}

/// Connects to C++ and Rust servers.
pub struct WsClient {
    events: Receiver<ClientEvent>,
    /// `None` after the last event.
    socket: Option<u32>,
    /// Until when the server has to answer.
    deadline: Option<Instant>,
}

impl WsClient {
    /// Returns at once; the outcome comes as an event.
    pub fn connect(address: &ServerAddress) -> Self {
        let (sender, events) = channel();
        let socket = match open(address, &sender) {
            Ok(socket) => Some(SOCKETS.with_borrow_mut(|sockets| {
                let id = sockets.keys().max().map_or(0, |id| id + 1);
                sockets.insert(id, socket);
                id
            })),
            Err(error) => {
                let _ = sender.send(ClientEvent::Closed(Closed::Unreachable(error)));
                None
            }
        };
        Self {
            events,
            socket,
            deadline: Some(Instant::now() + CONNECT_LIMIT),
        }
    }
}

impl ClientTransport for WsClient {
    fn poll(&mut self) -> Option<ClientEvent> {
        let mut event = self.events.try_recv().ok();
        if event.is_none()
            && self.socket.is_some()
            && self
                .deadline
                .is_some_and(|deadline| Instant::now() > deadline)
        {
            let reason = "no answer".to_owned();
            event = Some(ClientEvent::Closed(Closed::Unreachable(reason)));
        }
        match event {
            Some(ClientEvent::Connected) => self.deadline = None,
            Some(ClientEvent::Closed(_)) => self.close(),
            _ => {}
        }
        event
    }

    fn send(&mut self, message: Vec<u8>) -> bool {
        SOCKETS.with_borrow(|sockets| {
            let Some(Socket { socket, .. }) = self.socket.and_then(|id| sockets.get(&id)) else {
                return false;
            };
            socket.ready_state() == WebSocket::OPEN && socket.send_with_u8_array(&message).is_ok()
        })
    }

    fn close(&mut self) {
        if let Some(id) = self.socket.take() {
            SOCKETS.with_borrow_mut(|sockets| sockets.remove(&id));
        }
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn open(address: &ServerAddress, events: &Sender<ClientEvent>) -> Result<Socket, String> {
    let scheme = if is_encrypted(&address.host) {
        "wss"
    } else {
        "ws"
    };
    let socket = WebSocket::new(&format!("{scheme}://{address}")).map_err(|error| {
        let error = error.dyn_ref::<js_sys::Error>();
        error.map_or_else(String::new, |error| error.message().into())
    })?;
    socket.set_binary_type(BinaryType::Arraybuffer);

    let is_open = Rc::new(Cell::new(false));
    let (sender, opened) = (events.clone(), is_open.clone());
    let on_open = Closure::<dyn FnMut()>::new(move || {
        opened.set(true);
        let _ = sender.send(ClientEvent::Connected);
    });
    let sender = events.clone();
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        if event.data().is_instance_of::<js_sys::ArrayBuffer>() {
            let bytes = js_sys::Uint8Array::new(&event.data()).to_vec();
            let _ = sender.send(ClientEvent::Message(bytes));
        }
    });
    let sender = events.clone();
    let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
        let _ = sender.send(ClientEvent::Closed(match event.code() {
            close_code::TRY_AGAIN => Closed::ServerFull,
            // Browsers do not tell pages more.
            ABNORMAL if is_open.get() => Closed::Lost("the server or the network is gone".into()),
            ABNORMAL => Closed::Unreachable("no answer".into()),
            code => Closed::ByServer {
                code,
                reason: event.reason(),
            },
        }));
    });
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    Ok(Socket {
        socket,
        _on_open: on_open,
        _on_message: on_message,
        _on_close: on_close,
    })
}

/// Pages from an encrypted address may open only encrypted connections, except to this computer.
fn is_encrypted(host: &str) -> bool {
    let is_here = matches!(host, "localhost" | "127.0.0.1");
    let protocol = web_sys::window().and_then(|window| window.location().protocol().ok());
    !is_here && protocol.is_some_and(|protocol| protocol == "https:")
}

pub fn default_port(host: &str) -> u16 {
    if is_encrypted(host) { 443 } else { 80 }
}
