use std::hash::{BuildHasher, RandomState};
use std::io::{self, Cursor, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use data_encoding::BASE64;

use super::frame::{self, parse_close, read_frame};
use super::link::{Limits, Link, Side};
use super::{
    ClientEvent, ClientTransport, Clock, Closed, Delivery, MESSAGE_LIMIT, ServerAddress,
    close_code, http,
};

const CONNECT_LIMIT: Duration = Duration::from_secs(10);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
/// For the question which map is played.
const QUESTION_LIMIT: Duration = Duration::from_secs(4);
/// How long a server that can be reached may take to answer it. Without the answer the wrong map
/// would be drawn.
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
const LONGEST_ANSWER: u64 = 65_536;

/// Connects to C++ and Rust servers.
pub struct WsClient {
    events: Receiver<ClientEvent>,
    state: Arc<Mutex<State>>,
}

enum State {
    Connecting,
    Open(Arc<Link>),
    Closed,
}

impl WsClient {
    /// Returns at once; the outcome comes as an event.
    pub fn connect(address: &ServerAddress) -> Self {
        let (sender, events) = channel();
        let state = Arc::new(Mutex::new(State::Connecting));
        let address = address.clone();
        let shared = state.clone();
        thread::Builder::new()
            .name("ws-client".into())
            .spawn(move || {
                let end = run(&address, &shared, &sender);
                *lock(&shared) = State::Closed;
                let _ = sender.send(ClientEvent::Closed(end));
            })
            .expect("a thread can be started");
        Self { events, state }
    }
}

impl ClientTransport for WsClient {
    fn poll(&mut self) -> Option<ClientEvent> {
        self.events.try_recv().ok()
    }

    fn send(&mut self, message: Vec<u8>) -> bool {
        match &*lock(&self.state) {
            State::Open(link) => link.send(&message, Delivery::Event),
            _ => false,
        }
    }

    fn close(&mut self) {
        let state = std::mem::replace(&mut *lock(&self.state), State::Closed);
        if let State::Open(link) = state {
            link.close(close_code::NORMAL, "");
        }
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().expect("no panics with the lock")
}

fn run(address: &ServerAddress, state: &Mutex<State>, events: &Sender<ClientEvent>) -> Closed {
    let (stream, early) = match open(address) {
        Ok(opened) => opened,
        Err(closed) => return closed,
    };
    let link = match Link::new(stream, Side::Client, true, Limits::default()) {
        Ok(link) => Arc::new(link),
        Err(error) => return Closed::Unreachable(error.to_string()),
    };
    {
        let mut state = lock(state);
        if matches!(*state, State::Closed) {
            return Closed::Lost("it was closed".into());
        }
        *state = State::Open(link.clone());
        let _ = events.send(ClientEvent::Connected);
    }
    thread::scope(|scope| {
        scope.spawn(|| link.run_writer(&Clock::new()));
        link.read(early, MESSAGE_LIMIT, |message| {
            let _ = events.send(ClientEvent::Message(message));
        })
    })
}

/// The map that is played on a server, if it tells; C++ servers do not. Takes a while.
pub fn announced_map(address: &ServerAddress) -> Option<String> {
    let stream = reach(address, QUESTION_LIMIT).ok()?;
    let ask = || -> io::Result<String> {
        stream.set_read_timeout(Some(ANSWER_LIMIT))?;
        stream.set_write_timeout(Some(QUESTION_LIMIT))?;
        let request = format!(
            "GET /health HTTP/1.1\r\nHost: {}:{}\r\nUser-Agent: asciicker-rust\r\n\
             Connection: close\r\n\r\n",
            address.host, address.port
        );
        (&stream).write_all(request.as_bytes())?;
        let mut answer = String::new();
        (&stream).take(LONGEST_ANSWER).read_to_string(&mut answer)?;
        Ok(answer)
    };
    http::text_field(&ask().ok()?, "map")
}

fn reach(address: &ServerAddress, limit: Duration) -> Result<TcpStream, Closed> {
    let unreachable = |error: io::Error| Closed::Unreachable(error.to_string());
    let targets = (address.host.as_str(), address.port)
        .to_socket_addrs()
        .map_err(unreachable)?;
    let mut connected = Err(Closed::Unreachable("the name has no address".into()));
    // C++ servers listen on IPv4 only, so those addresses first.
    let (first, second): (Vec<_>, Vec<_>) = targets.partition(|target| target.is_ipv4());
    for target in first.iter().chain(&second) {
        connected = TcpStream::connect_timeout(target, limit).map_err(unreachable);
        if connected.is_ok() {
            break;
        }
    }
    connected
}

/// Connects and shakes hands. Returns the first bytes after the handshake, too.
fn open(address: &ServerAddress) -> Result<(TcpStream, Vec<u8>), Closed> {
    let unreachable = |error: io::Error| Closed::Unreachable(error.to_string());
    let mut stream = reach(address, CONNECT_LIMIT)?;
    let prepare = |stream: &TcpStream| {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(HANDSHAKE_LIMIT))?;
        stream.set_write_timeout(Some(HANDSHAKE_LIMIT))
    };
    prepare(&stream).map_err(unreachable)?;

    let random = RandomState::new();
    let key = BASE64.encode(&u128::to_le_bytes(
        u128::from(random.hash_one(0)) << 64 | u128::from(random.hash_one(1)),
    ));
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}:{}\r\nUser-Agent: asciicker-rust\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\
         Upgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
        address.path, address.host, address.port
    );
    stream.write_all(request.as_bytes()).map_err(unreachable)?;

    // A full server sends a close frame instead of an answer.
    let mut start = [0; 1];
    stream.read_exact(&mut start).map_err(unreachable)?;
    if start[0] == 0x80 | frame::CLOSE {
        let mut input = Cursor::new(start).chain(&stream);
        let frame = read_frame(&mut input, MESSAGE_LIMIT).map_err(unreachable)?;
        let (code, reason) = parse_close(&frame.payload);
        return Err(if code == close_code::TRY_AGAIN {
            Closed::ServerFull
        } else {
            Closed::ByServer { code, reason }
        });
    }
    let deadline = Instant::now() + HANDSHAKE_LIMIT;
    let (lines, mut rest) =
        http::read_head(&mut stream, deadline, start.into()).map_err(unreachable)?;
    if !lines[0].starts_with("HTTP/1.1 101") {
        let _ = (&stream).take(1024).read_to_end(&mut rest);
        let body = String::from_utf8_lossy(&rest);
        let reason = body.trim();
        return Err(Closed::Refused(if reason.is_empty() {
            lines[0].clone()
        } else {
            reason.to_owned()
        }));
    }
    if http::header(&lines, "Sec-WebSocket-Accept") != Some(http::accept_key(&key).as_str()) {
        return Err(Closed::Refused("this is not a WebSocket server".into()));
    }
    Ok((stream, rest))
}
