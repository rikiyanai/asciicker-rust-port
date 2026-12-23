//! The commands that open no window: the text menu, the check of the installation and the
//! map editor.

use std::io::{self, BufRead, Write};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::Command;

use bevy::asset::io::file::FileAssetReader;

use crate::cli::LaunchOptions;
use crate::maps::default_map_file;
use crate::window::FONT_SIZES;

const TOWN: &str = "numabe/.run/fl4876_builds/live_numabe";

/// The folder with `assets/`.
pub fn install_dir() -> PathBuf {
    FileAssetReader::get_base_path()
}

/// A checkout of the CP437 runtime, which holds the Numabe town and its editor.
fn runtime_dir() -> Result<PathBuf, String> {
    let installed = install_dir().join("runtime");
    let dir = std::env::var_os("ASCIICKER_RUNTIME_DIR").map_or(installed, PathBuf::from);
    if dir.join(TOWN).join("output.a3d").is_file() {
        return Ok(dir);
    }
    Err(format!(
        "the Numabe town is not in {}. Run the installer again and let it add the town, or set \
         ASCIICKER_RUNTIME_DIR to a checkout of AsciickerY92-CP437-runtime",
        dir.display()
    ))
}

/// Start on the Numabe town with its meshes and trains.
pub fn choose_numabe(options: &mut LaunchOptions) -> Result<(), String> {
    let town = runtime_dir()?.join(TOWN);
    options.map = Some(town.join("output.a3d").to_string_lossy().into_owned());
    options.mesh_root = Some(town.join("meshes"));
    options.train_routes = Some(town.join("output.trains.json"));
    Ok(())
}

/// Serve the HTML map editor until it is stopped.
pub fn run_editor() -> Result<(), String> {
    let runtime = runtime_dir()?;
    let candidates = if cfg!(windows) {
        [".venv/Scripts/python.exe", "python"]
    } else {
        [".venv/bin/python", "python3"]
    };
    let own_python = runtime.join(candidates[0]);
    let python = if own_python.is_file() {
        own_python
    } else {
        candidates[1].into()
    };
    println!("Open the address of the map editor in a browser. Ctrl+C ends it.");
    let status = Command::new(python)
        .args(["-X", "utf8", "tools/numabe/run.py", "editor"])
        .current_dir(&runtime)
        .env("PYTHONUTF8", "1")
        .status()
        .map_err(|error| format!("the map editor needs Python: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the map editor ended with {status}"))
    }
}

/// Look for the fonts, meshes and sprites that every game needs.
pub fn check_assets() -> Result<(), String> {
    let dir = install_dir();
    if !dir.join("assets").is_dir() {
        return Err(format!(
            "the folder {} is missing. Start the game from its installation, or set \
             BEVY_ASSET_ROOT to the folder that contains assets",
            dir.join("assets").display()
        ));
    }
    let fonts = FONT_SIZES.map(|size| format!("assets/fonts/cp437_{size}x{size}.png"));
    let mut missing: Vec<String> = fonts.into_iter().collect();
    missing.extend(["assets/meshes", "assets/sprites"].map(String::from));
    missing.retain(|path| !dir.join(path).exists());
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the installation in {} is incomplete: {}. Run the installer again",
        dir.display(),
        missing.join(", ")
    ))
}

/// Look for the files that the game cannot do without. Returns what to print.
pub fn check() -> Result<String, String> {
    check_assets()?;
    let dir = install_dir();
    let map = default_map_file();
    if !map.is_file() {
        return Err(format!(
            "the map {} is missing. Run the installer again",
            map.display()
        ));
    }
    let report = serde_json::json!({
        "status": "ready",
        "version": env!("CARGO_PKG_VERSION"),
        "folder": dir,
        "map": map,
        "numabe": runtime_dir().is_ok(),
    });
    Ok(report.to_string())
}

const MENU: &str = "
Asciicker
  1  Play
  2  Play on another map
  3  Play with friends: let others join
  4  Join a server
  5  Walk the Numabe map
  6  Open the Numabe map editor
  7  Run a server only
  8  Check the installation
  q  Quit";

/// The text menu. Every choice runs this program again.
pub fn run_launcher() -> io::Result<()> {
    let program = std::env::current_exe()?;
    loop {
        println!("{MENU}");
        let Some(choice) = ask("Choose [1]: ")? else {
            return Ok(());
        };
        let arguments: Vec<String> = match choice.to_ascii_lowercase().as_str() {
            "" | "1" => vec!["play".into()],
            "2" => match ask_for_map()? {
                Some(map) => vec!["play".into(), "--map".into(), map],
                None => continue,
            },
            "3" | "7" => {
                let mut arguments = vec![if choice == "3" { "host" } else { "server" }.into()];
                match ask_for_server()? {
                    Some(server) => arguments.extend(server),
                    None => continue,
                }
                arguments
            }
            "4" => match ask("Address, [USER@]HOST[:PORT]: ")? {
                Some(address) if !address.is_empty() => vec!["join".into(), address],
                _ => continue,
            },
            "5" => vec!["numabe".into()],
            "6" => vec!["editor".into()],
            "8" => vec!["check".into()],
            "q" | "quit" | "exit" => return Ok(()),
            _ => {
                println!("Choose 1 to 8 or q.");
                continue;
            }
        };
        let status = Command::new(&program).args(arguments).status()?;
        if !status.success() {
            println!("Ended with {status}.");
        }
    }
}

/// One line of input. `None` when there is no more input.
fn ask(question: &str) -> io::Result<Option<String>> {
    print!("{question}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        println!();
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

fn ask_for_map() -> io::Result<Option<String>> {
    let maps = maps();
    for (index, map) in maps.iter().enumerate() {
        let name = map.file_name().unwrap_or_default().to_string_lossy();
        println!("  {:>2}  {name}", index + 1);
    }
    let Some(answer) = ask("Number of the map, or a path: ")? else {
        return Ok(None);
    };
    if answer.is_empty() {
        return Ok(None);
    }
    let listed = answer.parse::<usize>().ok();
    let listed = listed.and_then(|number| maps.get(number.checked_sub(1)?));
    let map = listed.cloned().unwrap_or(PathBuf::from(answer));
    if map.is_file() {
        return Ok(Some(map.to_string_lossy().into_owned()));
    }
    println!("{} does not exist.", map.display());
    Ok(None)
}

/// The installed maps and those of the runtime, by name.
fn maps() -> Vec<PathBuf> {
    let mut folders = vec![
        install_dir().join("assets"),
        install_dir().join("assets/a3d"),
    ];
    if let Ok(runtime) = runtime_dir() {
        folders.push(runtime.join("numabe/assets/a3d"));
    }
    let mut maps: Vec<PathBuf> = folders.iter().flat_map(|folder| maps_in(folder)).collect();
    let default = default_map_file();
    if !maps.contains(&default) {
        maps.push(default);
    }
    maps.sort_by_key(|map| map.file_name().map(|name| name.to_ascii_lowercase()));
    maps
}

fn maps_in(folder: &Path) -> Vec<PathBuf> {
    let entries = folder.read_dir().into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    paths
        .filter(|path| path.extension().is_some_and(|extension| extension == "a3d"))
        .collect()
}

fn ask_for_server() -> io::Result<Option<Vec<String>>> {
    let defaults = LaunchOptions::default();
    let mut arguments = Vec::new();
    let Some(players) = ask(&format!("Number of players [{}]: ", defaults.max_players))? else {
        return Ok(None);
    };
    if !players.is_empty() {
        arguments.extend(["--max-players".into(), players]);
    }
    let Some(port) = ask(&format!("Port [{}]: ", defaults.port))? else {
        return Ok(None);
    };
    let shown_port = if port.is_empty() {
        defaults.port.to_string()
    } else {
        port.clone()
    };
    if !port.is_empty() {
        arguments.extend(["--port".into(), port]);
    }
    match lan_address() {
        Some(address) => println!("Others in this network join {address}:{shown_port}"),
        None => println!("This computer is not in a network."),
    }
    Ok(Some(arguments))
}

/// The address of this computer in its network.
fn lan_address() -> Option<std::net::IpAddr> {
    // Connecting a UDP socket sends nothing. It only selects the route.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}
