//! The real C++ game as a client of the Rust server. Build it with
//! `scripts/cp437_reference/build_server.sh` and then `build_client.sh`, and run this with
//! `ASCIICKER_CPP_SERVER=<folder of client.exe> cargo test -p asciicker-sim --test cpp_client -- --ignored`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use asciicker_sim::catalog::item_id;
use asciicker_sim::client::*;
use asciicker_sim::map_data::{MapData, MapItem};
use asciicker_sim::movement::{Area, Soup, Surroundings, TerrainPatch};
use asciicker_sim::protocol::*;
use asciicker_sim::server::{Rng, Server, ServerConfig};
use asciicker_sim::transport::*;

/// The ground of the small map that the C++ client loads.
const GROUND: u16 = 57;
const BLOCK: [f32; 3] = [-2.8, -69.0, GROUND as f32];

struct Flat;

impl Surroundings for Flat {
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
                    heights: &[[GROUND; 5]; 5],
                    visual: &[[0; 8]; 8],
                    diag: 0,
                });
            }
        }
    }

    fn terrain_height(&self, _x: f32, _y: f32) -> Option<f32> {
        Some(GROUND.into())
    }

    fn ground_below(&self, _x: f64, _y: f64) -> Option<f32> {
        Some(GROUND.into())
    }
}

fn folder() -> PathBuf {
    std::env::var_os("ASCIICKER_CPP_SERVER")
        .expect("ASCIICKER_CPP_SERVER is not set")
        .into()
}

fn contract() -> Contract {
    if folder().ends_with("root") {
        Contract::root()
    } else {
        Contract::numabe()
    }
}

/// The Rust server in this thread.
struct Host {
    server: Server,
    address: SocketAddr,
    last: Instant,
}

impl Host {
    fn start(max_players: u8, limits: Limits, map: MapData) -> Self {
        let transport = WsServer::bind(WsServerConfig {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            max_players: max_players.into(),
            keepalive: true,
            limits,
            page: None,
        })
        .unwrap();
        let address = transport.local_addr();
        let config = ServerConfig {
            max_players,
            contract: contract(),
            sphere: None,
            fly: false,
        };
        let transport = Box::new(transport);
        Self {
            server: Server::new(config, map, Arc::new(Flat), transport, Rng::new(1)),
            address,
            last: Instant::now(),
        }
    }

    fn update(&mut self) {
        self.server.update(self.last.elapsed());
        self.last = Instant::now();
    }
}

/// What the C++ client last told about itself; see `windows/client.cpp`.
#[derive(Debug, Clone, Default)]
struct Report {
    /// Id, tick, whether alive in the world, health.
    me: [i64; 4],
    pos: [f32; 3],
    /// Skin, position and name.
    players: BTreeMap<u16, (u32, [f32; 3], String)>,
    npcs: BTreeMap<u16, [f32; 3]>,
    /// Definition, owner and flags.
    items: BTreeMap<u16, [u16; 3]>,
}

struct CppClient {
    process: Child,
    lines: Receiver<String>,
    coming: Report,
    report: Report,
    said: Vec<(u16, String)>,
    end: Option<String>,
}

impl CppClient {
    fn start(host: &Host, name: &str, skin: &str) -> Self {
        let port = host.address.port().to_string();
        let mut process = Command::new(folder().join("client.exe"))
            .args(["127.0.0.1", &port, name, skin, "assets/a3d/blocks.a3d"])
            .current_dir(folder())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in output.split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                if std::env::var_os("CLIENT_LOG").is_some() {
                    println!("client: {line}");
                }
                if line.starts_with('@') && sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            process,
            lines,
            coming: Report::default(),
            report: Report::default(),
            said: Vec::new(),
            end: None,
        }
    }

    fn tell(&mut self, command: &str) {
        let input = self.process.stdin.as_mut().unwrap();
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
    }

    fn press(&mut self, key: &str) {
        self.tell(&format!("down {key}"));
        self.tell(&format!("up {key}"));
    }

    fn read(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            let words: Vec<&str> = line.splitn(8, ' ').collect();
            let number = |at: usize| words[at].parse::<f64>().unwrap();
            let id = || number(1) as u16;
            let pos = |at: usize| [at, at + 1, at + 2].map(|at| number(at) as f32);
            match words[0] {
                "@me" => {
                    self.coming.me = [1, 2, 3, 4].map(|at| number(at) as i64);
                    self.coming.pos = pos(5);
                }
                "@player" => {
                    let player = (number(6) as u32, pos(3), words[7].to_owned());
                    self.coming.players.insert(id(), player);
                }
                "@npc" => {
                    self.coming.npcs.insert(id(), pos(4));
                }
                "@item" => {
                    let item = [2, 3, 4].map(|at| number(at) as u16);
                    self.coming.items.insert(id(), item);
                }
                "@said" => self.said.push((id(), words[2..].join(" "))),
                "@end" => self.report = std::mem::take(&mut self.coming),
                _ => self.end = Some(line),
            }
        }
    }

    fn is_playing(&self) -> bool {
        self.report.me[2] == i64::from(life::ALIVE)
    }
}

impl Drop for CppClient {
    /// It ends when its standard input does.
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let start = Instant::now();
        while self.process.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(5) {
                self.process.kill().unwrap();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

struct RustClient {
    session: ClientSession,
    control: Control,
    news: Vec<News>,
    start: Instant,
}

impl RustClient {
    fn join(host: &Host, name: &str) -> Self {
        let address: ServerAddress = host.address.to_string().parse().unwrap();
        let connect: Connect = Box::new(move || Box::new(WsClient::connect(&address)));
        Self {
            session: ClientSession::new(connect, contract(), name, ""),
            control: Control::default(),
            news: Vec::new(),
            start: Instant::now(),
        }
    }

    fn frame(&mut self) {
        self.session
            .update(self.start.elapsed().as_micros() as u64 + 1);
        self.news.extend(self.session.take_news());
        self.session.control(self.control);
        self.control.jump = false;
    }
}

/// Runs the server and everybody until something is true.
fn play_until(
    host: &mut Host,
    cpp: &mut [&mut CppClient],
    mut rust: Option<&mut RustClient>,
    seconds: u64,
    what: &str,
    mut is_true: impl FnMut(&[&mut CppClient], Option<&RustClient>) -> bool,
) {
    let start = Instant::now();
    loop {
        host.update();
        cpp.iter_mut().for_each(|client| client.read());
        if let Some(rust) = &mut rust {
            rust.frame();
        }
        if is_true(cpp, rust.as_deref()) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(seconds),
            "{what}: {:?} {:?}",
            cpp[0].report,
            cpp[0].end
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    (from[0] - to[0]).hypot(from[1] - to[1])
}

fn map() -> MapData {
    MapData {
        items: vec![MapItem {
            definition: 420,
            style: 0,
            pos: BLOCK,
            story_id: -1,
        }],
        ..MapData::default()
    }
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_and_a_rust_player_meet() {
    let mut host = Host::start(4, Limits::default(), map());
    let mut ann = CppClient::start(&host, "Ann", "witch");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let start = ann.report.pos;
    assert_eq!(ann.report.me[0], 0);
    assert_eq!(ann.report.me[3], 100);
    assert!(distance(start, [-2.8, -73.6, 0.0]) < 0.1, "{start:?}");
    // The C++ game takes what lies near by itself, but not a placed block.
    let owner = |cpp: &CppClient| cpp.report.items.values().next().unwrap()[1];
    let flags = |cpp: &CppClient| cpp.report.items.values().next().unwrap()[2];
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        5,
        "the pickup",
        |cpp, _| owner(cpp[0]) == 0,
    );
    // U holds what is chosen in the open inventory.
    ann.press("b");
    ann.press("u");
    play_until(&mut host, &mut [&mut ann], None, 5, "holding", |cpp, _| {
        flags(cpp[0]) & item_state::EQUIPPED != 0
    });
    ann.press("b");
    // The companion may stand in the way; then somewhere else.
    for step in 0.. {
        assert!(step < 10, "no place for the block");
        ann.press("p");
        let begin = Instant::now();
        play_until(
            &mut host,
            &mut [&mut ann],
            None,
            5,
            "an answer",
            |cpp, _| {
                flags(cpp[0]) & item_state::PLACED != 0
                    || begin.elapsed() > Duration::from_millis(500)
            },
        );
        if flags(&ann) & item_state::PLACED != 0 {
            break;
        }
        let from = ann.report.pos;
        ann.tell("down d");
        play_until(&mut host, &mut [&mut ann], None, 5, "a step", |cpp, _| {
            distance(cpp[0].report.pos, from) > 4.0
        });
        ann.tell("up d");
    }
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        5,
        "the block stays",
        |cpp, _| {
            assert_eq!(owner(cpp[0]), NOBODY);
            begin.elapsed() > Duration::from_millis(2500)
        },
    );

    let mut bob = RustClient::join(&host, "Bob");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob joins",
        |cpp, bob| {
            *bob.unwrap().session.phase() == Phase::Playing
                && cpp[0]
                    .report
                    .players
                    .get(&1)
                    .is_some_and(|bob| bob.0 == 101)
        },
    );
    assert_eq!(ann.report.players[&1].2, "Bob");
    let world = bob.session.world();
    assert_eq!(world.name(0), Some("Ann"));
    assert_eq!(world.appearance(0).unwrap().subject_key, "witch_player");
    let placed = world.items().next().unwrap();
    assert_ne!(placed.state_flags & item_state::PLACED, 0);
    // Their companions.
    assert_eq!(ann.report.npcs.len(), 2);

    // Ann runs by a key of the C++ game.
    let start = ann.report.pos;
    ann.tell("down w");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Ann runs",
        |cpp, bob| {
            let seen = bob.unwrap().session.world().actor(0).unwrap();
            distance(seen.state.pos, start) > 20.0 && distance(cpp[0].report.pos, start) > 20.0
        },
    );
    ann.tell("up w");
    ann.tell("down space");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann jumps",
        |_, bob| {
            bob.unwrap().session.world().actor(0).unwrap().state.pos[2] > f32::from(GROUND) + 40.0
        },
    );
    ann.tell("up space");
    // Bob runs, and the C++ game sees it.
    let bob_start = ann.report.players[&1].1;
    bob.control.force = [0.0, 1.0, 0.0];
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob runs",
        |cpp, _| distance(cpp[0].report.players[&1].1, bob_start) > 20.0,
    );
    bob.control.force = [0.0; 3];
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "rest",
        |_, _| begin.elapsed() > Duration::from_millis(1500),
    );
    let at = |id: u16| bob.session.world().actor(id).unwrap().state.pos;
    assert!(distance(ann.report.pos, at(0)) < 0.5);
    assert!(distance(ann.report.players[&1].1, at(1)) < 0.5);

    // Talk in both directions, and another skin.
    bob.session.say(b"hello Ann");
    ann.press("tab");
    ann.tell("type hi Bob");
    ann.press("tab");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "talk",
        |cpp, bob| {
            cpp[0].said.contains(&(1, "hello Ann".into()))
                && bob
                    .unwrap()
                    .news
                    .iter()
                    .any(|news| matches!(news, News::Said { id: 0, text, .. } if text == b"hi Bob"))
        },
    );
    // The game has opened the next talk box; an empty one is closed.
    ann.press("tab");
    ann.press("k");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann's skin",
        |_, bob| {
            let look = bob.unwrap().session.world().appearance(0).unwrap();
            look.subject_key != "witch_player"
        },
    );
    bob.session.next_skin();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Bob's skin",
        |cpp, _| cpp[0].report.players[&1].0 == 102,
    );

    ann.tell("quit");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann leaves",
        |cpp, bob| cpp[0].end.is_some() && bob.unwrap().session.world().actor(0).is_none(),
    );
    assert_eq!(ann.end.as_deref(), Some("@left"));
}

/// Steps and pillars are additions of the Rust game.
#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_bears_items_that_it_does_not_know() {
    const UNKNOWN: [u16; 2] = [item_id::STEPS, item_id::PILLAR];
    let items = UNKNOWN.map(|definition| MapItem {
        definition,
        style: 0,
        pos: BLOCK,
        story_id: i32::from(definition),
    });
    let map = MapData {
        items: items.into(),
        ..MapData::default()
    };
    let mut host = Host::start(4, Limits::default(), map);
    let mut ann = CppClient::start(&host, "Ann", "witch");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing() && cpp[0].report.items.len() == 2,
    );
    let mut bob = RustClient::join(&host, "Bob");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob joins",
        |_, bob| bob.unwrap().session.me().is_some(),
    );
    for id in UNKNOWN {
        bob.session.pick_up(id);
    }
    for id in UNKNOWN {
        bob.session.use_item(id);
        let is_placed = |cpp: &CppClient| cpp.report.items[&id][2] & item_state::PLACED != 0;
        for step in 0.. {
            assert!(step < 10, "no place for {id}");
            bob.session.place_item(id, 0.0);
            let begin = Instant::now();
            play_until(
                &mut host,
                &mut [&mut ann],
                Some(&mut bob),
                5,
                "an answer",
                |cpp, _| is_placed(cpp[0]) || begin.elapsed() > Duration::from_millis(500),
            );
            if is_placed(&ann) {
                break;
            }
            bob.control.force = [1.0, 0.0, 0.0];
            let begin = Instant::now();
            play_until(
                &mut host,
                &mut [&mut ann],
                Some(&mut bob),
                5,
                "a step",
                |_, _| begin.elapsed() > Duration::from_millis(400),
            );
            bob.control.force = [0.0; 3];
        }
        assert_eq!(ann.report.items[&id][0], id);
    }
    // It plays on beside them, looks at its inventory and tries to take them.
    let start = ann.report.pos;
    for key in ["b", "b", "1", "2"] {
        ann.press(key);
    }
    ann.tell("down s");
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Ann runs",
        |_, bob| {
            let seen = bob.unwrap().session.world().actor(0).unwrap();
            distance(seen.state.pos, start) > 10.0 && begin.elapsed() > Duration::from_secs(3)
        },
    );
    assert_eq!(ann.end, None);
    assert!(ann.is_playing());
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_answers_pings_and_is_refused_and_dropped() {
    let limits = Limits {
        ping: Duration::from_millis(300),
        idle: Duration::from_millis(1500),
        ..Limits::default()
    };
    let mut host = Host::start(2, limits, map());
    let mut ann = CppClient::start(&host, "Ann", "");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let refused = Some("@refused".to_owned());
    let mut other = CppClient::start(&host, "Ann", "");
    play_until(
        &mut host,
        &mut [&mut other, &mut ann],
        None,
        10,
        "the same name",
        |cpp, _| cpp[0].end.is_some(),
    );
    assert_eq!(other.end, refused);
    let mut bob = CppClient::start(&host, "Bob", "");
    play_until(
        &mut host,
        &mut [&mut bob, &mut ann],
        None,
        90,
        "Bob joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let mut third = CppClient::start(&host, "Eve", "");
    play_until(
        &mut host,
        &mut [&mut third, &mut ann, &mut bob],
        None,
        10,
        "full",
        |cpp, _| cpp[0].end.is_some(),
    );
    assert_eq!(third.end, refused);

    // Longer than a silent client may stay.
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann, &mut bob],
        None,
        5,
        "waiting",
        |cpp, _| {
            assert_eq!([&cpp[0].end, &cpp[1].end], [&None, &None]);
            begin.elapsed() > Duration::from_secs(4)
        },
    );
    assert_eq!(ann.report.players[&1].2, "Bob");
    assert_eq!(bob.report.players[&0].2, "Ann");

    // Both games end. One whose send fails first frees its server in the middle of a frame and
    // crashes, which is a bug of the C++ client.
    drop(host);
    let begin = Instant::now();
    for client in [&mut ann, &mut bob] {
        while client.process.try_wait().unwrap().is_none() {
            assert!(begin.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
