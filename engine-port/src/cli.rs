//! The command line and the environment variables of the program, as plain data.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

use bevy::prelude::Resource;

use crate::maps::{StartOptions, default_map_file};

pub const USAGE: &str = "\
Asciicker

Usage: asciicker [COMMAND] [OPTIONS] [MAP.a3d]

Commands (without one the main menu opens):
  play                      start the game at once
  join [USER@]HOST[:PORT][/PATH]
                            play on somebody's server
  host                      play, and let others join
  server                    run a server only
  launcher                  choose from a text menu
  numabe                    walk through the Numabe town
  editor                    open the Numabe map editor
  web-pack [MAP.a3d...]     write all or these maps, and what the game needs, for browsers
  editor-pack               write what the renderer of the map editor needs
  check                     check the installed files

Options:
  --map PATH                map to play on (also: any argument ending in .a3d)
  --auto-start-map PATH     the same, without the main menu
  --skin NAME               appearance of the player
  -url ADDRESS              same as join ADDRESS
  --port N                  port of host and server [8080]
  --bind ADDRESS            address on which they listen, 127.0.0.1 admits only this
                            computer [0.0.0.0, everyone]
  --max-players N           players that host and server admit, 1-50 [5]
  --new-structures          lay out structures that are still being tried, on the server that
                            this starts
  --break-blocks            swords break placed blocks on the server that this starts
  --web DIR                 page of the browser client, for host and server to hand out and for
                            web-pack and editor-pack to write to
  --world-geometry KIND     euclidean or spherical [euclidean]
  --renderer classic_cp437  choose characters as the C++ runtime does, not by the shape of
                            what they show
  --term                    play in this terminal instead of a window
  --observe-render DIR      write one picture as .xp, .json and .jsonl to DIR, then exit
  --view-tuple FILE         camera, light and water of that picture
  --schema-version VERSION  note a version in the message about that picture
  -h, --help
  -V, --version

Variables: ASCIICKER_CELL_PX (size of a character, 4-40, or legacy), ASCIICKER_WINDOW_SIZE (WxH),
ASCIICKER_SKIN, ASCIICKER_SPAWN_X, _Y, _Z, _YAW, _DIR, ASCIICKER_WATER_LEVEL,
ASCIICKER_DEBUG_FLY_MODE=1, ASCIICKER_DEBUG_BLOCK_BREAK=1 (same as --break-blocks),
ASCIICKER_ACTIVE_MESH_ROOT, ASCIICKER_TRAIN_ROUTES, ASCIICKER_TRAIN_TIME_OFFSET_S,
ASCIICKER_AUTO_SHOT_ON_FIRST_FRAME, ASCIICKER_CAPTURE_FRAME (writes the window to this .png once),
ASCIICKER_OBSERVE_RENDER_FRAMES, _INTERVAL_S, _DELAY_S,
ASCIICKER_RUNTIME_DIR (checkout with the Numabe town and its editor)
";

const DEFAULT_PORT: u16 = 8080;
const DEFAULT_MAX_PLAYERS: u8 = 5;
/// Ids from 50 belong to NPCs.
const MAX_PLAYERS: u8 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Menu,
    Play,
    Join,
    Host,
    Server,
    Launcher,
    Numabe,
    Editor,
    Check,
    WebPack,
    /// Write [`crate::web_pack::EDITOR_PACK`].
    EditorPack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldGeometry {
    Euclidean,
    Spherical,
}

/// How large a character is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellSize {
    /// The font closest to this many pixels.
    Pixels(f32),
    /// The font that divides the window into about 120x75 cells.
    FitWindow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObserveOptions {
    pub out_dir: PathBuf,
    pub view_tuple: Option<PathBuf>,
    pub schema_version: String,
    pub frames: u32,
    pub interval_s: f64,
    pub delay_s: f64,
}

#[derive(Resource, Debug, Clone, PartialEq)]
pub struct LaunchOptions {
    pub command: Command,
    /// Path of a file or of an asset.
    pub map: Option<String>,
    /// Skip the main menu.
    pub auto_start: bool,
    pub skin: Option<String>,
    /// `[user@]host[:port][/path]` of the server to join.
    pub server: Option<String>,
    pub port: u16,
    pub bind: IpAddr,
    pub max_players: u8,
    pub web: Option<PathBuf>,
    /// For [`Command::WebPack`].
    pub packed_maps: Vec<String>,
    pub world_geometry: WorldGeometry,
    /// Players of servers in this process may fly.
    pub fly: bool,
    /// Weapons break blocks on servers in this process.
    pub break_blocks: bool,
    /// The maps of servers in this process have structures that nobody has approved yet.
    pub new_structures: bool,
    pub start: StartOptions,
    pub mesh_root: Option<PathBuf>,
    pub train_routes: Option<PathBuf>,
    pub train_time_offset_s: f32,
    /// Choose characters as the C++ runtime does.
    pub classic_renderer: bool,
    pub terminal: bool,
    pub observe: Option<ObserveOptions>,
    pub shot_on_first_frame: bool,
    /// Write the pixels of the window to this image file once.
    pub capture_frame: Option<PathBuf>,
    pub cell_size: CellSize,
    /// In logical pixels.
    pub window_size: [u32; 2],
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            command: Command::Menu,
            map: None,
            auto_start: false,
            skin: None,
            server: None,
            port: DEFAULT_PORT,
            bind: Ipv4Addr::UNSPECIFIED.into(),
            max_players: DEFAULT_MAX_PLAYERS,
            web: None,
            packed_maps: Vec::new(),
            world_geometry: WorldGeometry::Euclidean,
            fly: false,
            break_blocks: false,
            new_structures: false,
            start: StartOptions::default(),
            mesh_root: None,
            train_routes: None,
            train_time_offset_s: 0.0,
            classic_renderer: false,
            terminal: false,
            observe: None,
            shot_on_first_frame: false,
            capture_frame: None,
            cell_size: CellSize::Pixels(12.0),
            window_size: [1280, 720],
        }
    }
}

impl LaunchOptions {
    /// Where `host` and `server` wait for players.
    pub fn listen_address(&self) -> SocketAddr {
        SocketAddr::new(self.bind, self.port)
    }

    /// The chosen map, or the file of the default map.
    pub fn map_path(&self) -> String {
        match &self.map {
            Some(map) => map.clone(),
            None => default_map_file().to_string_lossy().into_owned(),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Invocation {
    Run(Box<LaunchOptions>),
    Help,
    Version,
}

/// Parse the arguments after the program name. `variable` looks up environment variables.
pub fn parse(
    args: impl IntoIterator<Item = String>,
    variable: impl Fn(&str) -> Option<String>,
) -> Result<Invocation, String> {
    let mut options = from_variables(&variable);
    let mut observe_dir = None;
    let mut view_tuple = None;
    let mut schema_version = String::new();

    let mut args = args.into_iter().peekable();
    if let Some(command) = args.peek().and_then(|arg| parse_command(arg)) {
        args.next();
        options.command = command;
    }
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Invocation::Help),
            "-V" | "--version" => return Ok(Invocation::Version),
            "-map" | "--map" | "--world" => options.map = Some(value()?),
            "--auto-start-map" => {
                options.map = Some(value()?);
                options.auto_start = true;
            }
            "-skin" | "--skin" => options.skin = Some(value()?),
            "-url" | "--url" => options.server = Some(value()?),
            "--port" => options.port = number(&arg, &value()?, 1..=u16::MAX)?,
            "--bind" => {
                options.bind = value()?
                    .parse()
                    .map_err(|_| format!("{arg} must be an IP address"))?;
            }
            "--max-players" => {
                options.max_players = number(&arg, &value()?, 1..=MAX_PLAYERS)?;
            }
            "--break-blocks" => options.break_blocks = true,
            "--new-structures" => options.new_structures = true,
            "--web" => options.web = Some(value()?.into()),
            "--world-geometry" => {
                options.world_geometry = match value()?.as_str() {
                    "euclidean" => WorldGeometry::Euclidean,
                    "spherical" => WorldGeometry::Spherical,
                    _ => return Err(format!("{arg} must be euclidean or spherical")),
                }
            }
            "-term" | "--term" => options.terminal = true,
            "--observe-render" => observe_dir = Some(PathBuf::from(value()?)),
            "--view-tuple" => view_tuple = Some(PathBuf::from(value()?)),
            "--schema-version" => schema_version = value()?,
            "--renderer" => {
                if value()? != "classic_cp437" {
                    return Err(format!("{arg} must be classic_cp437"));
                }
                options.classic_renderer = true;
            }
            "--profile-workspace" => {
                value()?;
            }
            _ if !arg.starts_with('-') && arg.ends_with(".a3d") => match options.command {
                Command::WebPack => options.packed_maps.push(arg),
                _ => options.map = Some(arg),
            },
            _ if !arg.starts_with('-')
                && options.command == Command::Join
                && options.server.is_none() =>
            {
                options.server = Some(arg);
            }
            _ => return Err(format!("unknown argument {arg}, see --help")),
        }
    }

    if options.command == Command::Join && options.server.is_none() {
        return Err("join needs an address: [USER@]HOST[:PORT][/PATH]".into());
    }
    if matches!(options.command, Command::WebPack | Command::EditorPack) && options.web.is_none() {
        return Err("packs need --web DIR".into());
    }
    options.observe = observe_dir.map(|out_dir| ObserveOptions {
        out_dir,
        view_tuple,
        schema_version,
        frames: variable_number(&variable, "ASCIICKER_OBSERVE_RENDER_FRAMES")
            .unwrap_or(1)
            .max(1),
        interval_s: variable_number(&variable, "ASCIICKER_OBSERVE_RENDER_INTERVAL_S")
            .unwrap_or(5.0),
        delay_s: variable_number(&variable, "ASCIICKER_OBSERVE_RENDER_DELAY_S").unwrap_or(0.0),
    });
    options.auto_start |= options.observe.is_some()
        || matches!(
            options.command,
            Command::Play | Command::Join | Command::Host | Command::Numabe
        );
    Ok(Invocation::Run(Box::new(options)))
}

fn parse_command(arg: &str) -> Option<Command> {
    Some(match arg {
        "play" => Command::Play,
        "join" => Command::Join,
        "host" => Command::Host,
        "server" => Command::Server,
        "launcher" => Command::Launcher,
        "numabe" => Command::Numabe,
        "editor" => Command::Editor,
        "web-pack" => Command::WebPack,
        "editor-pack" => Command::EditorPack,
        "check" | "--check" => Command::Check,
        _ => return None,
    })
}

fn from_variables(variable: &impl Fn(&str) -> Option<String>) -> LaunchOptions {
    let defaults = LaunchOptions::default();
    let number = |name| variable_number::<f32>(variable, name);
    let flag = |name| variable(name).is_some_and(|value| !value.is_empty() && value != "0");
    LaunchOptions {
        map: variable("A3D_MAP"),
        skin: variable("ASCIICKER_SKIN").filter(|skin| !skin.is_empty()),
        start: StartOptions {
            pos: [
                number("ASCIICKER_SPAWN_X"),
                number("ASCIICKER_SPAWN_Y"),
                number("ASCIICKER_SPAWN_Z"),
            ],
            yaw: number("ASCIICKER_SPAWN_YAW"),
            dir: number("ASCIICKER_SPAWN_DIR"),
            water: number("ASCIICKER_WATER_LEVEL"),
        },
        mesh_root: variable("ASCIICKER_ACTIVE_MESH_ROOT").map(PathBuf::from),
        train_routes: variable("ASCIICKER_TRAIN_ROUTES").map(PathBuf::from),
        train_time_offset_s: number("ASCIICKER_TRAIN_TIME_OFFSET_S").unwrap_or(0.0),
        fly: flag("ASCIICKER_DEBUG_FLY_MODE"),
        break_blocks: flag("ASCIICKER_DEBUG_BLOCK_BREAK"),
        shot_on_first_frame: flag("ASCIICKER_AUTO_SHOT_ON_FIRST_FRAME"),
        capture_frame: variable("ASCIICKER_CAPTURE_FRAME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
        cell_size: match variable("ASCIICKER_CELL_PX").as_deref() {
            Some("legacy" | "auto") => CellSize::FitWindow,
            Some(value) => match value.trim().parse() {
                Ok(pixels) if pixels > 0.0 => CellSize::Pixels(pixels),
                _ => defaults.cell_size,
            },
            None => defaults.cell_size,
        },
        window_size: variable("ASCIICKER_WINDOW_SIZE")
            .and_then(|value| parse_window_size(&value))
            .unwrap_or(defaults.window_size),
        ..defaults
    }
}

fn parse_window_size(value: &str) -> Option<[u32; 2]> {
    let (width, height) = value.split_once('x')?;
    let (width, height) = (width.trim().parse().ok()?, height.trim().parse().ok()?);
    ((320..=16384).contains(&width) && (200..=16384).contains(&height)).then_some([width, height])
}

fn variable_number<T: FromStr>(
    variable: &impl Fn(&str) -> Option<String>,
    name: &str,
) -> Option<T> {
    variable(name)?.trim().parse().ok()
}

fn number<T: FromStr + PartialOrd + std::fmt::Display>(
    option: &str,
    value: &str,
    range: std::ops::RangeInclusive<T>,
) -> Result<T, String> {
    let number = value.parse().ok().filter(|number| range.contains(number));
    number.ok_or_else(|| format!("{option} must be {} to {}", range.start(), range.end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with(args: &str, variables: &[(&str, &str)]) -> Result<LaunchOptions, String> {
        let variable = |name: &str| {
            let found = variables.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.to_string())
        };
        match parse(args.split_whitespace().map(str::to_string), variable)? {
            Invocation::Run(options) => Ok(*options),
            other => panic!("{other:?}"),
        }
    }

    fn run(args: &str) -> LaunchOptions {
        run_with(args, &[]).expect(args)
    }

    #[test]
    fn no_arguments_open_the_menu() {
        assert_eq!(run(""), LaunchOptions::default());
    }

    #[test]
    fn maps_are_accepted_in_every_form_of_the_runtime() {
        for args in ["--map a.a3d", "-map a.a3d", "a.a3d", "server --world a.a3d"] {
            let options = run(args);
            assert_eq!(options.map.as_deref(), Some("a.a3d"), "{args}");
            assert!(!options.auto_start, "{args}");
        }
        assert!(run("--auto-start-map a.a3d").auto_start);
        assert!(run("play a.a3d").auto_start);
    }

    #[test]
    fn servers_are_joined_by_command_or_option() {
        let address = "ann@example.org:9000/ws/y8/";
        for args in [format!("join {address}"), format!("-url {address}")] {
            assert_eq!(run(&args).server.as_deref(), Some(address), "{args}");
        }
        assert!(run_with("join", &[]).is_err());
    }

    #[test]
    fn hosts_take_a_port_and_a_number_of_players() {
        let options = run("host --port 9000 --bind 127.0.0.1 --max-players 12 --skin wolfie");
        assert_eq!(options.listen_address().to_string(), "127.0.0.1:9000");
        assert_eq!(run("server").listen_address().to_string(), "0.0.0.0:8080");
        assert_eq!(options.command, Command::Host);
        assert_eq!((options.port, options.max_players), (9000, 12));
        assert_eq!(options.skin.as_deref(), Some("wolfie"));
        for args in [
            "host --max-players 51",
            "host --port 0",
            "host --port x",
            "host --bind here",
        ] {
            assert!(run_with(args, &[]).is_err(), "{args}");
        }
    }

    #[test]
    fn the_browser_client_is_packed_and_handed_out() {
        let options = run("web-pack --web page a.a3d b.a3d");
        assert_eq!(options.command, Command::WebPack);
        assert_eq!(options.packed_maps, ["a.a3d", "b.a3d"]);
        for args in ["web-pack a.a3d", "editor-pack"] {
            assert!(run_with(args, &[]).is_err(), "{args}");
        }
        assert_eq!(run("server --web page").web, Some("page".into()));
    }

    #[test]
    fn mistakes_are_reported() {
        for args in ["--mpa a.a3d", "--map", "--world-geometry flat", "wolfie"] {
            assert!(run_with(args, &[]).is_err(), "{args}");
        }
    }

    #[test]
    fn observation_skips_the_menu() {
        let variables = [("ASCIICKER_OBSERVE_RENDER_FRAMES", "3")];
        let options = run_with("--observe-render out --view-tuple view.json", &variables).unwrap();
        assert!(options.auto_start);
        let observe = options.observe.unwrap();
        assert_eq!(observe.out_dir, PathBuf::from("out"));
        assert_eq!(observe.view_tuple, Some(PathBuf::from("view.json")));
        assert_eq!((observe.frames, observe.interval_s), (3, 5.0));
    }

    #[test]
    fn variables_are_read_and_options_win() {
        let variables = [
            ("ASCIICKER_SKIN", "a"),
            ("ASCIICKER_CELL_PX", "20"),
            ("ASCIICKER_WINDOW_SIZE", "1920x1080"),
            ("ASCIICKER_SPAWN_Y", "-3.5"),
            ("ASCIICKER_WATER_LEVEL", "60"),
        ];
        let options = run_with("--skin b", &variables).unwrap();
        assert_eq!(options.skin.as_deref(), Some("b"));
        assert_eq!(options.cell_size, CellSize::Pixels(20.0));
        assert_eq!(options.window_size, [1920, 1080]);
        assert_eq!(options.start.pos, [None, Some(-3.5), None]);
        assert_eq!(options.start.water, Some(60.0));
        assert!(!options.break_blocks);
        for (args, value) in [("server --break-blocks", "0"), ("server", "1")] {
            let options = run_with(args, &[("ASCIICKER_DEBUG_BLOCK_BREAK", value)]).unwrap();
            assert!(options.break_blocks);
        }
        assert!(!options.new_structures);
        assert!(
            run_with("host --new-structures", &[])
                .unwrap()
                .new_structures
        );

        let variables = [
            ("ASCIICKER_CELL_PX", "legacy"),
            ("ASCIICKER_WINDOW_SIZE", "10x10"),
        ];
        let options = run_with("", &variables).unwrap();
        assert_eq!(options.cell_size, CellSize::FitWindow);
        assert_eq!(options.window_size, [1280, 720]);
    }
}
