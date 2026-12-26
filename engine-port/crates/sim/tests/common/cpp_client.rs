//! The C++ game without a window, a Rust client, and the Rust server that both play on.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asciicker_sim::client::*;
use asciicker_sim::creatures;
use asciicker_sim::map_data::MapData;
use asciicker_sim::movement::Surroundings;
use asciicker_sim::protocol::*;
use asciicker_sim::server::{Rng, Server, ServerConfig};
use asciicker_sim::skins::Skins;
use asciicker_sim::transport::*;

pub fn folder() -> PathBuf {
    std::env::var_os("ASCIICKER_CPP_SERVER")
        .expect("ASCIICKER_CPP_SERVER is not set")
        .into()
}

pub fn contract() -> Contract {
    if folder().ends_with("root") {
        Contract::root()
    } else {
        Contract::numabe()
    }
}

/// The Rust server in this thread.
pub struct Host {
    server: Server,
    pub address: SocketAddr,
    last: Instant,
    progress: Arc<Mutex<Progress>>,
}

/// What a test waits for, and when the server last ran.
struct Progress {
    what: String,
    last: Instant,
}

/// Ends the tests if the server stands still, because then no other limit is looked at.
fn watch(progress: &Arc<Mutex<Progress>>) {
    const LIMIT: Duration = Duration::from_secs(30);
    let progress = Arc::downgrade(progress);
    std::thread::spawn(move || {
        while let Some(progress) = progress.upgrade() {
            let (what, still) = {
                let progress = progress.lock().unwrap();
                (progress.what.clone(), progress.last.elapsed())
            };
            if still > LIMIT {
                eprintln!("the server stands still since {still:?} while waiting for: {what}");
                std::process::exit(101);
            }
            drop(progress);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

impl Host {
    pub fn start(
        max_players: u8,
        limits: Limits,
        map: MapData,
        land: Arc<dyn Surroundings>,
    ) -> Self {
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
            skins: Skins::built_in(),
        };
        let transport = Box::new(transport);
        let progress = Arc::new(Mutex::new(Progress {
            what: "the start".into(),
            last: Instant::now(),
        }));
        watch(&progress);
        Self {
            progress,
            server: Server::new(config, map, land, transport, Rng::new(1)),
            address,
            last: Instant::now(),
        }
    }

    /// Puts the creatures of a map on it, as the program does.
    #[allow(dead_code)]
    pub fn settle(&mut self, map: &str) {
        self.server.settle(creatures::of_map(map));
    }

    pub fn update(&mut self) {
        self.server.update(self.last.elapsed());
        self.last = Instant::now();
        self.progress.lock().unwrap().last = self.last;
    }
}

/// What the C++ client last told about itself; see `windows/client.cpp`.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Id, tick, whether alive in the world, health.
    pub me: [i64; 4],
    pub pos: [f32; 3],
    /// Skin, position and name.
    pub players: BTreeMap<u16, (u32, [f32; 3], String)>,
    /// Whether alive in the world, health and position.
    pub npcs: BTreeMap<u16, ([i64; 2], [f32; 3])>,
    /// Definition, owner and flags.
    pub items: BTreeMap<u16, [u16; 3]>,
}

const SILENT_END: &str = "ended without a word:";

pub struct CppClient {
    pub process: Child,
    lines: Receiver<String>,
    coming: Report,
    pub report: Report,
    pub said: Vec<(u16, String)>,
    /// How it ended: its last word, or how the process ended without one.
    pub end: Option<String>,
}

impl CppClient {
    /// `map` is a file in `assets/a3d` of the folder.
    pub fn start(host: &Host, name: &str, skin: &str, map: &str) -> Self {
        let port = host.address.port().to_string();
        let mut process = Command::new(folder().join("client.exe"))
            .args(["127.0.0.1", &port, name, skin])
            .arg(format!("assets/a3d/{map}"))
            .current_dir(folder())
            // It forgets the start of the map while it loads. From its own, at 40960, it refuses
            // to be placed near the origin.
            .env("ASCIICKER_SPAWN_Z", "0")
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

    pub fn tell(&mut self, command: &str) {
        let input = self.process.stdin.as_mut().unwrap();
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
    }

    pub fn press(&mut self, key: &str) {
        self.tell(&format!("down {key}"));
        self.tell(&format!("up {key}"));
    }

    pub fn read(&mut self) {
        loop {
            let line = match self.lines.try_recv() {
                Ok(line) => line,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    // It crashes if the connection ends while it sends.
                    if self.end.is_none()
                        && let Some(status) = self.process.try_wait().unwrap()
                    {
                        self.end = Some(format!("{SILENT_END} {status}"));
                    }
                    return;
                }
            };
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
                    let state = [2, 3].map(|at| number(at) as i64);
                    self.coming.npcs.insert(id(), (state, pos(4)));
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

    pub fn is_playing(&self) -> bool {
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

pub struct RustClient {
    pub session: ClientSession,
    pub control: Control,
    pub news: Vec<News>,
    start: Instant,
}

impl RustClient {
    pub fn join(host: &Host, name: &str) -> Self {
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
pub fn play_until(
    host: &mut Host,
    cpp: &mut [&mut CppClient],
    mut rust: Option<&mut RustClient>,
    seconds: u64,
    what: &str,
    mut is_true: impl FnMut(&[&mut CppClient], Option<&RustClient>) -> bool,
) {
    let start = Instant::now();
    host.progress.lock().unwrap().what = what.into();
    loop {
        host.update();
        cpp.iter_mut().for_each(|client| client.read());
        if let Some(rust) = &mut rust {
            rust.frame();
        }
        if is_true(cpp, rust.as_deref()) {
            if start.elapsed() > Duration::from_secs(20) {
                println!("{what}: only after {:?}", start.elapsed());
            }
            return;
        }
        let has_crashed = cpp.iter().any(|client| {
            let end = client.end.as_deref();
            end.is_some_and(|end| end.starts_with(SILENT_END))
        });
        assert!(
            start.elapsed() < Duration::from_secs(seconds) && !has_crashed,
            "{what}: {:?} {:?}",
            cpp[0].report,
            cpp[0].end
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

pub fn distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    (from[0] - to[0]).hypot(from[1] - to[1])
}
