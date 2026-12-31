//! One player walks and another one watches, over real sockets and in real time. How late is the
//! walker shown, before and after long frames of the watcher and with a bad network in between?
//!
//! The bad network is made here: a relay that keeps the bytes back. For a real one, let something
//! lead from another machine back to a port of this one, and give both the port and the address
//! that leads to it: `ASCIICKER_WATCH=8796,127.0.0.1:9102 cargo test -p asciicker-sim --test
//! watching -- --ignored --nocapture over_a_given_network`.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use asciicker_sim::client::*;
use asciicker_sim::map_data::MapData;
use asciicker_sim::movement::{Area, Soup, Surroundings, TerrainPatch};
use asciicker_sim::protocol::*;
use asciicker_sim::server::{Rng, Server, ServerConfig};
use asciicker_sim::skins::Skins;
use asciicker_sim::transport::*;

const TICK: Duration = Duration::from_micros(TICK_US);
const FRAME: Duration = Duration::from_micros(16_667);
const SECOND: Duration = Duration::from_secs(1);

/// Level ground without an end.
struct Plain;

impl Surroundings for Plain {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |axis: usize| {
            let patch = |at: f64| (at / 8.0).floor() as i32;
            patch(area.center[axis] - area.reach[axis])
                ..=patch(area.center[axis] + area.reach[axis])
        };
        for y in range(1) {
            for x in range(0) {
                soup.add_patch(&TerrainPatch {
                    corner: [x * 8, y * 8],
                    heights: &[[100; 5]; 5],
                    visual: &[[0; 8]; 8],
                    diag: 0,
                });
            }
        }
    }

    fn terrain_height(&self, _x: f32, _y: f32) -> Option<f32> {
        Some(100.0)
    }

    fn ground_below(&self, _x: f64, _y: f64) -> Option<f32> {
        Some(100.0)
    }
}

/// Ends its threads.
#[derive(Clone, Default)]
struct Ending(Arc<AtomicBool>);

impl Ending {
    fn is_near(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn serve(port: u16) -> (SocketAddr, Ending) {
    let transport = WsServer::bind(WsServerConfig {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        max_players: 2,
        keepalive: true,
        limits: Limits::default(),
        page: None,
    })
    .unwrap();
    let address = transport.local_addr();
    let config = ServerConfig {
        max_players: 2,
        contract: Contract::numabe(),
        sphere: None,
        fly: false,
        skins: Skins::built_in(),
    };
    let ending = Ending::default();
    let is_ending = ending.0.clone();
    thread::spawn(move || {
        let transport = Box::new(transport);
        let map = MapData::default();
        let mut server = Server::new(config, map, Arc::new(Plain), transport, Rng::new(1));
        let mut updated = Instant::now();
        while !is_ending.load(Ordering::Relaxed) {
            let now = Instant::now();
            server.update(now - updated);
            updated = now;
            sleep(TICK.saturating_sub(now.elapsed()));
        }
        server.shutdown();
    });
    (address, ending)
}

/// Stands between a client and the server.
struct Relay {
    address: SocketAddr,
    /// Nothing gets through, as while a lost packet is sent again; all of it follows then.
    is_held: Arc<AtomicBool>,
}

impl Relay {
    /// Everything takes `delay` and up to `jitter` more, but keeps its order.
    fn start(server: SocketAddr, delay: Duration, jitter: Duration) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let is_held = Arc::new(AtomicBool::new(false));
        let held = is_held.clone();
        thread::spawn(move || {
            let (client, _) = listener.accept().unwrap();
            let server = TcpStream::connect(server).unwrap();
            for (from, to, seed) in [(&client, &server, 1), (&server, &client, 2)] {
                let (from, to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                to.set_nodelay(true).unwrap();
                pass_on(from, to, delay, jitter, seed, held.clone());
            }
        });
        Self { address, is_held }
    }
}

fn pass_on(
    mut from: TcpStream,
    mut to: TcpStream,
    delay: Duration,
    jitter: Duration,
    mut random: u32,
    is_held: Arc<AtomicBool>,
) {
    let (sender, waiting): (_, Receiver<(Instant, Vec<u8>)>) = channel();
    thread::spawn(move || {
        let mut buffer = [0; 65_536];
        loop {
            let length = match from.read(&mut buffer) {
                Ok(length @ 1..) => length,
                // Shown if a test fails, because then it may be the reason.
                end => break println!("the relay reads no more: {end:?}"),
            };
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let part = f64::from(random >> 8) / f64::from(1 << 24);
            let due = Instant::now() + delay + jitter.mul_f64(part);
            if sender.send((due, buffer[..length].to_vec())).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        for (due, bytes) in waiting {
            sleep(due.saturating_duration_since(Instant::now()));
            while is_held.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(1));
            }
            if let Err(error) = to.write_all(&bytes) {
                println!("the relay writes no more: {error:?}");
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Both);
    });
}

fn join(address: &str, name: &str) -> ClientSession {
    let address: ServerAddress = address.parse().unwrap();
    let connect = move || -> Box<dyn ClientTransport> { Box::new(WsClient::connect(&address)) };
    ClientSession::new(Box::new(connect), Contract::numabe(), name, "")
}

fn play_until(
    session: &mut ClientSession,
    start: Instant,
    is_done: impl Fn(&ClientSession) -> bool,
) {
    let begin = Instant::now();
    while !is_done(session) {
        assert!(begin.elapsed() < 15 * SECOND, "{:?}", session.phase());
        session.update(start.elapsed().as_micros() as u64);
        sleep(FRAME);
    }
}

fn way(from: [f32; 3], to: [f32; 3]) -> f32 {
    (to[0] - from[0]).hypot(to[1] - from[1])
}

/// How far the walker has come and when, by its own connection.
#[derive(Clone, Default)]
struct Walk(Arc<Mutex<Vec<(Instant, f32)>>>);

impl Walk {
    /// When the walker was there.
    fn time_of(&self, distance: f32) -> Option<Instant> {
        let walk = self.0.lock().unwrap();
        let next = walk.partition_point(|&(_, there)| there < distance);
        let ((from_time, from), (to_time, to)) =
            (*walk.get(next.checked_sub(1)?)?, *walk.get(next)?);
        let part = f64::from((distance - from) / (to - from));
        Some(from_time + (to_time - from_time).mul_f64(part))
    }
}

/// Walks straight on. Returns the start.
fn walk(address: &str, walk: Walk, ending: &Ending) -> [f32; 3] {
    let start = Instant::now();
    let mut session = join(address, "Walker");
    play_until(&mut session, start, |session| session.me().is_some());
    let from = session.me().unwrap().state.pos;
    let is_ending = ending.0.clone();
    thread::spawn(move || {
        while !is_ending.load(Ordering::Relaxed) {
            session.update(start.elapsed().as_micros() as u64);
            session.control(Control {
                force: [0.0, 1.0, 0.0],
                ..Control::default()
            });
            let is_news = |news: &News| matches!(news, News::Snapshot { .. });
            if session.take_news().iter().any(is_news) {
                let distance = way(from, session.me().unwrap().state.pos);
                walk.0.lock().unwrap().push((Instant::now(), distance));
            }
            sleep(Duration::from_millis(2));
        }
    });
    from
}

/// What is seen of the walker.
struct Watcher {
    session: ClientSession,
    start: Instant,
    walk: Walk,
    from: [f32; 3],
    /// Where the walker was shown last.
    shown: f32,
    /// The longest way it has ever been set back in one frame.
    back: f32,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    /// Of the middle frame: how long ago the walker was where it is shown.
    late_ms: f64,
    /// How late the messages came, except for the latest twentieth.
    news_ms: f64,
    /// Part of the frames in which it stood still although there was news.
    still: f64,
    /// Part of the frames in which it stood still because nothing had come for longer than it is
    /// shown late. Then there is nothing left to show.
    cut_off: f64,
}

impl Watcher {
    fn new(address: &str, walk: Walk, from: [f32; 3]) -> Self {
        let start = Instant::now();
        let mut session = join(address, "Watcher");
        play_until(&mut session, start, |session| {
            *session.phase() == Phase::Playing && other(session).is_some()
        });
        Self {
            session,
            start,
            walk,
            from,
            shown: 0.0,
            back: 0.0,
        }
    }

    fn frame(&mut self) -> f32 {
        self.session.update(self.start.elapsed().as_micros() as u64);
        let time = self.start.elapsed();
        assert_eq!(*self.session.phase(), Phase::Playing, "after {time:?}");
        let distance = way(self.from, other(&self.session).unwrap().shown.pos);
        self.back = self.back.max(self.shown - distance);
        self.shown = distance;
        distance
    }

    fn watch(&mut self, time: Duration) -> Seen {
        let begin = Instant::now();
        let (mut late, mut news, mut told) = (Vec::new(), Vec::new(), None);
        let (mut frames, mut still, mut cut_off, mut before) = (0.0, 0.0, 0.0, None);
        let mut told_at = begin;
        while begin.elapsed() < time {
            let distance = self.frame();
            let now = Instant::now();
            if let Some(then) = self.walk.time_of(distance) {
                late.push((now - then).as_secs_f64() * 1000.0);
            }
            let newest = way(self.from, other(&self.session).unwrap().state.pos);
            let silence = now - told_at;
            if told.replace(newest).is_some_and(|told| told != newest) {
                told_at = now;
                if let Some(then) = self.walk.time_of(newest) {
                    news.push((now - then).as_secs_f64() * 1000.0);
                }
            }
            if before == Some(distance) {
                let is_cut_off = silence > Duration::from_millis(120);
                *(if is_cut_off { &mut cut_off } else { &mut still }) += 1.0;
            }
            before = Some(distance);
            frames += 1.0;
            sleep(FRAME.saturating_sub(now.elapsed()));
        }
        late.sort_by(f64::total_cmp);
        news.sort_by(f64::total_cmp);
        Seen {
            late_ms: late[late.len() / 2],
            news_ms: news.get(news.len() * 19 / 20).copied().unwrap_or(0.0),
            still: still / frames,
            cut_off: cut_off / frames,
        }
    }
}

fn other(session: &ClientSession) -> Option<&Actor> {
    // A joined player also creates companions/NPCs. Track the named walking
    // client, never whichever unrelated actor happens to be iterated first.
    let is_other = |actor: &&Actor| session.world().name(actor.id) == Some("Walker");
    session.world().actors().find(is_other)
}

/// What is seen before and after `trouble`, which comes five times.
fn compare(
    what: &str,
    [walker, watcher]: [&str; 2],
    mut trouble: impl FnMut(&mut Watcher),
) -> [Seen; 2] {
    let (ending, path) = (Ending::default(), Walk::default());
    let from = walk(walker, path.clone(), &ending);
    let mut watcher = Watcher::new(watcher, path, from);
    watcher.watch(2 * SECOND);
    // The first messages are shown without delay, so there is a step back then.
    watcher.back = 0.0;
    let before = watcher.watch(3 * SECOND);
    for _ in 0..5 {
        trouble(&mut watcher);
        watcher.watch(SECOND);
    }
    watcher.watch(2 * SECOND);
    let after = watcher.watch(3 * SECOND);
    println!(
        "{what}: before {before:?}, after {after:?}, back {}, cut off for {:.0} %",
        watcher.back,
        after.cut_off * 100.0
    );
    assert!(watcher.back < 0.01, "back by {}", watcher.back);
    assert!(!ending.is_near());
    [before, after]
}

/// Others are to be shown 120 ms after the late ones of the messages, by a clock that may be wrong
/// by 60 ms, and without jerks. How late those are depends on the network, and on how punctual this
/// machine is. Smaller delays that stay are found by the tests of the clock itself.
fn assert_in_time(seen: Seen) {
    let is_in_time = seen.late_ms < seen.news_ms + 180.0;
    assert!(is_in_time && seen.still < 0.1, "{seen:?}");
}

const PAUSE: Duration = Duration::from_millis(300);

fn stand_still(_: &mut Watcher) {
    sleep(PAUSE);
}

#[test]
fn long_frames_do_not_delay_what_is_seen_afterwards() {
    let (server, _ending) = serve(0);
    let address = server.to_string();
    let seen = compare("long frames", [&address, &address], stand_still);
    assert_in_time(seen[1]);
    // 120 ms, by a clock that may be wrong by 60 ms.
    let range = 60.0..seen[0].news_ms + 180.0;
    assert!(range.contains(&seen[0].late_ms), "{seen:?}");
}

#[test]
fn long_frames_on_a_slow_network_do_not_either() {
    let (server, _ending) = serve(0);
    let relay = Relay::start(server, Duration::from_millis(80), Duration::from_millis(20));
    let addresses = [&*server.to_string(), &*relay.address.to_string()];
    let seen = compare("slow, long frames", addresses, stand_still);
    assert_in_time(seen[1]);
}

#[test]
fn a_network_that_stops_for_a_moment_does_not_either() {
    let (server, _ending) = serve(0);
    let relay = Relay::start(server, Duration::from_millis(80), Duration::from_millis(20));
    let addresses = [&*server.to_string(), &*relay.address.to_string()];
    let is_held = relay.is_held.clone();
    let seen = compare("slow, stops", addresses, |watcher| {
        is_held.store(true, Ordering::Relaxed);
        watcher.watch(PAUSE);
        is_held.store(false, Ordering::Relaxed);
    });
    assert_in_time(seen[1]);
}

#[test]
#[ignore = "needs a way over another machine and ASCIICKER_WATCH"]
fn long_frames_over_a_given_network() {
    let way = std::env::var("ASCIICKER_WATCH").expect("ASCIICKER_WATCH is not set");
    let (port, watcher) = way.split_once(',').unwrap();
    let (server, _ending) = serve(port.parse().unwrap());
    let mut lags = Vec::new();
    let seen = compare("given network", [&server.to_string(), watcher], |watcher| {
        lags.push(watcher.session.lag_ms());
        stand_still(watcher);
    });
    // Such a network changes by itself, so this only tells.
    println!("{:+.0} ms", seen[1].late_ms - seen[0].late_ms);
    println!("there and back in ms: {lags:?}");
}

/// Goes back and forth beside the start, for somebody who watches in the game. Tells the time in
/// milliseconds since 1970 and the place.
#[test]
#[ignore = "needs a server, ASCIICKER_WALK=<address> and ASCIICKER_SECONDS"]
fn a_walker_to_be_watched() {
    let address = std::env::var("ASCIICKER_WALK").expect("ASCIICKER_WALK is not set");
    let seconds = std::env::var("ASCIICKER_SECONDS").map_or(60, |text| text.parse().unwrap());
    let start = Instant::now();
    let mut session = join(&address, "Walker");
    play_until(&mut session, start, |session| session.me().is_some());
    let middle = session.me().unwrap().state.pos[0] - 10.0;
    let mut force = -1.0;
    let begin = Instant::now();
    while begin.elapsed() < seconds * SECOND {
        session.update(start.elapsed().as_micros() as u64);
        let beside = session.me().unwrap().state.pos[0] - middle;
        if beside.abs() > 6.0 {
            force = -beside.signum();
        }
        session.control(Control {
            force: [force, 0.0, 0.0],
            ..Control::default()
        });
        let is_news = |news: &News| matches!(news, News::Snapshot { .. });
        if session.take_news().iter().any(is_news) {
            let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let [x, y, z] = session.me().unwrap().state.pos;
            println!("{} {x} {y} {z}", time.as_millis());
        }
        sleep(Duration::from_millis(2));
    }
    session.leave();
}
