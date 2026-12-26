use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use super::frame::{self, close_payload, write_frame};
use super::link::{Limits, Link, Side};
use super::{
    Clock, Closed, Delivery, Health, INBOUND_LIMIT, MESSAGE_LIMIT, ServerEvent, ServerTransport,
    close_code, files, http,
};
use crate::protocol::{ClientMessage, MAX_PLAYERS};

/// Connections that may be in their handshake at once.
const MAX_HANDSHAKES: usize = 64;
const ACCEPT_INTERVAL: Duration = Duration::from_millis(10);
/// How long a stopping server waits for its last messages to leave.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(2);
/// C++ servers read into a buffer of 2048 bytes, so no client sends more.
const LARGEST_REQUEST: usize = 2048;
/// C++ native clients read into a buffer of this size and leave when a message is larger.
const NATIVE_MESSAGE_LIMIT: usize = 2048;
const NATIVE_USER_AGENT: &str = "native-asciicker";
const CONNECTIONS_PER_ADDRESS: usize = 2;
/// The same behind a proxy on this machine, which names the address.
const CONNECTIONS_PER_FORWARDED_ADDRESS: usize = 4;
const FULL: &str = "SORRY, SERVER CURRENTLY AT MAX PLAYERS, PLEASE REFRESH YOUR BROWSER";
const TOO_MANY: &str = "Too many players from the same computer or network.";
const TICK_RATE: u32 = 30;

#[derive(Debug, Clone)]
pub struct WsServerConfig {
    pub addr: SocketAddr,
    /// 1 to 50.
    pub max_players: usize,
    /// Ping clients, and end connections without traffic.
    pub keepalive: bool,
    pub limits: Limits,
    /// Folder with the page of the browser client, if it is to be handed out.
    pub page: Option<PathBuf>,
}

/// Accepts C++ and Rust clients at `/ws/y8/`.
pub struct WsServer {
    shared: Arc<Shared>,
    events: Receiver<ServerEvent>,
    addr: SocketAddr,
}

struct Shared {
    keepalive: bool,
    limits: Limits,
    page: Option<PathBuf>,
    stopping: AtomicBool,
    clock: Clock,
    started: Instant,
    health: Mutex<Health>,
    map: OnceLock<String>,
    handshakes: AtomicUsize,
    /// Messages of each slot that the server has not taken yet.
    unread: Vec<AtomicUsize>,
    connections: Mutex<Connections>,
    ended: Condvar,
}

struct Connections {
    slots: Vec<Slot>,
    per_address: HashMap<IpAddr, usize>,
    /// Links whose threads still run.
    open: usize,
}

#[derive(Clone)]
enum Slot {
    Free,
    Handshake,
    Open {
        link: Arc<Link>,
        message_limit: usize,
    },
    /// Ended, but the server has not released it.
    Ended,
}

impl WsServer {
    pub fn bind(config: WsServerConfig) -> io::Result<Self> {
        let listener = TcpListener::bind(config.addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let slots = config.max_players.clamp(1, MAX_PLAYERS);
        let shared = Arc::new(Shared {
            keepalive: config.keepalive,
            limits: config.limits,
            page: config.page,
            stopping: AtomicBool::new(false),
            clock: Clock::new(),
            started: Instant::now(),
            health: Mutex::default(),
            map: OnceLock::new(),
            handshakes: AtomicUsize::new(0),
            unread: (0..slots).map(|_| AtomicUsize::new(0)).collect(),
            connections: Mutex::new(Connections {
                slots: vec![Slot::Free; slots],
                per_address: HashMap::new(),
                open: 0,
            }),
            ended: Condvar::new(),
        });
        let (sender, events) = channel();
        let accepting = shared.clone();
        thread::Builder::new()
            .name("ws-accept".into())
            .spawn(move || accept_connections(&listener, &accepting, &sender))?;
        Ok(Self {
            shared,
            events,
            addr,
        })
    }

    /// Tells everybody who asks `/health` which map is played, so that they load the same.
    pub fn announce_map(&self, name: &str) {
        let _ = self.shared.map.set(name.to_owned());
    }

    /// The port that was chosen, if port 0 was asked for.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
}

impl ServerTransport for WsServer {
    fn poll(&mut self) -> Option<ServerEvent> {
        let event = self.events.try_recv().ok()?;
        if let ServerEvent::Message { slot, .. } = &event {
            self.shared.unread[usize::from(*slot)].fetch_sub(1, Ordering::Relaxed);
        }
        Some(event)
    }

    fn send(&mut self, slot: u16, message: Vec<u8>, delivery: Delivery) -> bool {
        match self.shared.link(slot) {
            Some((link, _)) => link.send(&message, delivery),
            None => false,
        }
    }

    fn close(&mut self, slot: u16, code: u16, reason: &str) {
        if let Some((link, _)) = self.shared.link(slot) {
            link.close(code, reason);
        }
    }

    fn release(&mut self, slot: u16) {
        if let Some(slot @ Slot::Ended) = self.shared.lock().slots.get_mut(usize::from(slot)) {
            *slot = Slot::Free;
        }
    }

    fn message_limit(&self, slot: u16) -> usize {
        self.shared
            .link(slot)
            .map_or(MESSAGE_LIMIT, |(_, message_limit)| message_limit)
    }

    fn set_health(&mut self, health: Health) {
        *self.shared.health.lock().expect("no panics with the lock") = health;
    }

    fn shutdown(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        let connections = self.shared.lock();
        for slot in &connections.slots {
            if let Slot::Open { link, .. } = slot {
                link.close(close_code::GOING_AWAY, "server_shutdown");
            }
        }
        let _ = self
            .shared
            .ended
            .wait_timeout_while(connections, SHUTDOWN_LIMIT, |connections| {
                connections.open > 0
            });
    }
}

impl Drop for WsServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Connections> {
        self.connections.lock().expect("no panics with the lock")
    }

    fn link(&self, slot: u16) -> Option<(Arc<Link>, usize)> {
        match self.lock().slots.get(usize::from(slot)) {
            Some(Slot::Open {
                link,
                message_limit,
            }) => Some((link.clone(), *message_limit)),
            _ => None,
        }
    }

    fn health_answer(&self) -> String {
        let health = *self.health.lock().expect("no panics with the lock");
        let map = self.map.get().map_or(String::new(), |name| {
            format!(",\"map\":\"{}\"", http::escaped(name))
        });
        let body = format!(
            "{{\"process_alive\":{},\"tick_rate_hz\":{TICK_RATE},\"connected_players\":{},\
             \"memory_mb\":{:.1},\"uptime_seconds\":{:.0}{map}}}\n",
            health.ticking,
            health.connected_players,
            resident_megabytes(),
            self.started.elapsed().as_secs_f64()
        );
        http::answer(
            if health.ticking {
                "200 OK"
            } else {
                "503 Service Unavailable"
            },
            // Pages from elsewhere ask as well, before they join.
            "Content-Type: application/json\r\nCache-Control: no-store\r\n\
             Access-Control-Allow-Origin: *",
            &body,
        )
    }
}

/// Known on Linux only, as in C++.
fn resident_megabytes() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<f64>().ok());
    pages.unwrap_or(0.0) * 4.0 / 1024.0
}

fn accept_connections(listener: &TcpListener, shared: &Arc<Shared>, events: &Sender<ServerEvent>) {
    while !shared.stopping.load(Ordering::Acquire) {
        let Ok((stream, peer)) = listener.accept() else {
            thread::sleep(ACCEPT_INTERVAL);
            continue;
        };
        if shared.handshakes.fetch_add(1, Ordering::AcqRel) >= MAX_HANDSHAKES {
            shared.handshakes.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let shared = shared.clone();
        let events = events.clone();
        // A thread each, so that a silent client keeps nobody else waiting.
        let _ = thread::Builder::new()
            .name("ws-connection".into())
            .spawn(move || {
                let opened = open_connection(&shared, stream, peer.ip());
                shared.handshakes.fetch_sub(1, Ordering::AcqRel);
                if let Ok(Some((slot, address, link))) = opened {
                    run_connection(&shared, slot, &link, &events);
                    let mut connections = shared.lock();
                    connections.slots[usize::from(slot)] = Slot::Ended;
                    connections.open -= 1;
                    connections.leave(address);
                    // Under the lock, so that the event is there when the server asks again.
                    let _ = events.send(ServerEvent::Disconnected { slot });
                    drop(connections);
                    shared.ended.notify_all();
                }
            });
    }
}

type Opened = (u16, IpAddr, Arc<Link>);

/// The handshake. `None` if the connection was answered and is over.
fn open_connection(
    shared: &Shared,
    mut stream: TcpStream,
    peer: IpAddr,
) -> io::Result<Option<Opened>> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(shared.limits.handshake))?;
    stream.set_write_timeout(Some(shared.limits.handshake))?;
    let deadline = Instant::now() + shared.limits.handshake;
    let (lines, rest) = match http::read_head(&mut stream, deadline, Vec::new()) {
        Ok(head) => head,
        Err(error) => {
            let timeout = matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            );
            let reason = if timeout {
                "recv_timeout"
            } else {
                "recv_error"
            };
            return finish(shared, stream, http::refused(reason).as_bytes());
        }
    };
    if http::is_health_request(&lines) {
        return finish(shared, stream, shared.health_answer().as_bytes());
    }
    if let Some(page) = &shared.page
        && http::header(&lines, "Upgrade").is_none()
        && let Some(answer) = files::answer(page, &lines)
    {
        return finish(shared, stream, &answer);
    }
    let upgrade = match http::parse_upgrade(&lines, &rest) {
        Ok(upgrade) => upgrade,
        Err(reason) => return finish(shared, stream, http::refused(reason).as_bytes()),
    };
    let Some(slot) = shared.lock().claim_slot() else {
        // As C++ does, without a handshake: clients recognise the bytes. Browsers would not
        // tell the page about them.
        let mut bytes = match upgrade.is_browser {
            true => http::accepted(&upgrade.key).into_bytes(),
            false => Vec::new(),
        };
        let payload = close_payload(close_code::TRY_AGAIN, FULL);
        write_frame(&mut bytes, frame::CLOSE, &payload, None);
        return finish(shared, stream, &bytes);
    };
    let opened = greet(shared, stream, peer, &upgrade);
    let mut connections = shared.lock();
    let state = &mut connections.slots[usize::from(slot)];
    match opened {
        Ok(Ok((address, link, message_limit))) => {
            *state = Slot::Open {
                link: link.clone(),
                message_limit,
            };
            connections.open += 1;
            shared.unread[usize::from(slot)].store(0, Ordering::Relaxed);
            if shared.stopping.load(Ordering::Acquire) {
                link.close(close_code::GOING_AWAY, "server_shutdown");
            }
            Ok(Some((slot, address, link)))
        }
        Ok(Err(stream)) => {
            *state = Slot::Free;
            drop(connections);
            // C++ hangs up without a word.
            let mut bytes = Vec::new();
            let payload = close_payload(close_code::POLICY, TOO_MANY);
            write_frame(&mut bytes, frame::CLOSE, &payload, None);
            finish(shared, stream, &bytes)
        }
        Err(error) => {
            *state = Slot::Free;
            Err(error)
        }
    }
}

/// Address, connection and largest message, or the stream if the address has too many.
type Greeted = Result<(IpAddr, Arc<Link>, usize), TcpStream>;

/// Answers the request and applies the limit per address.
fn greet(
    shared: &Shared,
    mut stream: TcpStream,
    peer: IpAddr,
    upgrade: &http::Upgrade,
) -> io::Result<Greeted> {
    stream.write_all(http::accepted(&upgrade.key).as_bytes())?;
    let (address, limit) = match upgrade.forwarded_for {
        Some(address) if peer == Ipv4Addr::LOCALHOST => {
            (address, CONNECTIONS_PER_FORWARDED_ADDRESS)
        }
        _ => (peer, CONNECTIONS_PER_ADDRESS),
    };
    if !shared.lock().enter(address, limit) {
        return Ok(Err(stream));
    }
    let message_limit = if upgrade.user_agent.starts_with(NATIVE_USER_AGENT) {
        NATIVE_MESSAGE_LIMIT
    } else {
        MESSAGE_LIMIT
    };
    match Link::new(stream, Side::Server, shared.keepalive, shared.limits) {
        Ok(link) => Ok(Ok((address, Arc::new(link), message_limit))),
        Err(error) => {
            shared.lock().leave(address);
            Err(error)
        }
    }
}

/// Sends a last answer and waits until the client has read it.
fn finish(shared: &Shared, mut stream: TcpStream, bytes: &[u8]) -> io::Result<Option<Opened>> {
    stream.write_all(bytes)?;
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut ignored = [0; 1024];
    let deadline = Instant::now() + shared.limits.handshake;
    while Instant::now() < deadline && matches!(stream.read(&mut ignored), Ok(1..)) {}
    Ok(None)
}

fn run_connection(shared: &Shared, slot: u16, link: &Arc<Link>, events: &Sender<ServerEvent>) {
    let _ = events.send(ServerEvent::Connected { slot });
    let opened = Instant::now();
    thread::scope(|scope| {
        scope.spawn(|| link.run_writer(&shared.clock));
        let end = link.read(Vec::new(), LARGEST_REQUEST, |bytes| {
            if let Ok(ClientMessage::LagProbe(probe)) = ClientMessage::decode(&bytes) {
                link.answer_lag(shared.clock.answer(probe));
                return;
            }
            let unread = &shared.unread[usize::from(slot)];
            if unread.load(Ordering::Relaxed) < INBOUND_LIMIT {
                unread.fetch_add(1, Ordering::Relaxed);
                let _ = events.send(ServerEvent::Message {
                    slot,
                    bytes,
                    received: Instant::now(),
                });
            }
        });
        if let Closed::Lost(reason) = end
            && !link.is_closing()
        {
            // The first is the time that `/health` tells too.
            let [time, age] = [shared.started, opened].map(|start| start.elapsed().as_secs());
            eprintln!("{time} s: lost the connection {slot} after {age} s: {reason}");
        }
    });
}

impl Connections {
    fn claim_slot(&mut self) -> Option<u16> {
        let index = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Slot::Free))?;
        self.slots[index] = Slot::Handshake;
        Some(index as u16)
    }

    fn enter(&mut self, address: IpAddr, limit: usize) -> bool {
        let count = self.per_address.entry(address).or_default();
        let free = *count < limit;
        if free {
            *count += 1;
        }
        free
    }

    fn leave(&mut self, address: IpAddr) {
        if let Some(count) = self.per_address.get_mut(&address) {
            *count -= 1;
            if *count == 0 {
                self.per_address.remove(&address);
            }
        }
    }
}
