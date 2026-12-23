//! Replays the runs recorded from the original Python viewers (scripts/record_reference.py)
//! and compares every screen, byte by byte through hashes.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use asciicker_viewer::cli::{
    CONTRACT_DATA, ContractArgs, Failure, INSPECTOR_DATA, InspectorArgs, Program,
};
use asciicker_viewer::contract::{Contract, Custom};
use asciicker_viewer::terminal::{Key, Terminal};
use asciicker_viewer::uv_data::UvData;
use asciicker_viewer::{resolve, sheet::hex};
use clap::Parser;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Deserialize)]
struct Run {
    /// The files beside the sheets: "sheets", "body map" or "skins".
    setup: String,
    args: Vec<String>,
    columns: usize,
    rows: usize,
    /// Seconds that pass, then the key.
    events: Vec<(f64, Option<String>)>,
    code: u8,
    /// Hashes of the output before each event, at the end, and of the errors if there are any.
    hashes: Vec<String>,
}

fn golden(name: &str) -> Vec<Run> {
    let text = std::fs::read_to_string(Path::new(CRATE).join("tests/golden").join(name)).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(CRATE).join("tests/fixtures").join(name)
}

struct Script {
    size: (usize, usize),
    now: f64,
    events: VecDeque<(f64, Option<Key>)>,
    outputs: Vec<String>,
    output: String,
}

impl Script {
    fn new(size: (usize, usize), events: impl IntoIterator<Item = (f64, Option<Key>)>) -> Self {
        let events = events.into_iter().collect();
        Self {
            size,
            now: 1000.0,
            events,
            outputs: Vec::new(),
            output: String::new(),
        }
    }
}

impl Terminal for Script {
    fn size(&self) -> (usize, usize) {
        self.size
    }

    fn now(&self) -> Duration {
        Duration::from_nanos((self.now * 1e9) as u64)
    }

    fn key(&mut self, _wait: Option<Duration>) -> io::Result<Option<Key>> {
        self.outputs.push(std::mem::take(&mut self.output));
        let (seconds, key) = self
            .events
            .pop_front()
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.now += seconds;
        Ok(key)
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        self.output.push_str(text);
        Ok(())
    }
}

fn key(name: &str) -> Key {
    match name {
        "UP" => Key::Up,
        "DOWN" => Key::Down,
        "LEFT" => Key::Left,
        "RIGHT" => Key::Right,
        "PAGEUP" => Key::PageUp,
        "PAGEDOWN" => Key::PageDown,
        "ESCAPE" | "\x1b" => Key::Escape,
        "ENTER" => Key::Enter,
        "BACKSPACE" => Key::Backspace,
        "CTRL_S" => Key::Save,
        "\x03" => Key::Interrupt,
        _ => Key::Char(name.chars().next().unwrap()),
    }
}

/// The outputs of a run, cut like the recorded ones, and its exit code.
fn play(run: &Run, program: Result<Program, Failure>) -> (u8, Vec<String>) {
    let events = run
        .events
        .iter()
        .map(|(wait, name)| (*wait, name.as_deref().map(key)));
    let mut script = Script::new((run.columns, run.rows), events);
    let result = program.and_then(|program| match program {
        Program::Print(text) => {
            script.output.push_str(&text);
            Ok(())
        }
        Program::Run(run) => run(&mut script).map_err(|error| Failure {
            code: 1,
            text: error.0,
        }),
    });
    let mut outputs = script.outputs;
    outputs.push(script.output);
    match result {
        Ok(()) => (0, outputs),
        Err(Failure { code, text }) => {
            outputs.push(format!("stderr: {text}\n"));
            (code, outputs)
        }
    }
}

/// `@` for the folder with the test files, and `/` in the path behind it.
fn normal(text: &str, folder: &Path) -> String {
    let folder = folder.to_str().unwrap();
    let text = text
        .replace(&folder.replace('\\', "\\\\"), "@")
        .replace(folder, "@");
    let mut out = String::with_capacity(text.len());
    let mut in_path = false;
    for c in text.chars() {
        in_path = c == '@' || in_path && (c.is_alphanumeric() || "_\\/.-".contains(c));
        if !in_path || c != '\\' {
            out.push(c);
        } else if !out.ends_with('/') {
            out.push('/');
        }
    }
    out
}

/// Replays all runs on all processors; `play` gives exit code and outputs of one.
fn compare(name: &str, runs: &[Run], play: impl Fn(&Run) -> (u8, Vec<String>) + Sync) {
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let screens = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) {
            scope.spawn(|| {
                while let Some((index, run)) =
                    Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, runs.get(i)?)))
                {
                    let (code, outputs) = play(run);
                    let hash = |text: &String| hex(&Sha256::digest(text))[..12].to_owned();
                    let hashes: Vec<String> = outputs.iter().map(hash).collect();
                    screens.fetch_add(hashes.len(), Ordering::Relaxed);
                    if (code, &hashes) == (run.code, &run.hashes) {
                        continue;
                    }
                    failed.fetch_add(1, Ordering::Relaxed);
                    let first = hashes.iter().zip(&run.hashes).position(|(a, b)| a != b);
                    eprintln!(
                        "{name} run {index} differs at output {first:?}: {:?}",
                        run.args
                    );
                    if let Some(folder) = std::env::var_os("VIEWER_SCREENS") {
                        let path = Path::new(&folder).join(format!("{name}-{index:04}.txt"));
                        std::fs::write(path, outputs.join("\n=====\n")).unwrap();
                    }
                }
            });
        }
    });
    let (failed, screens) = (failed.into_inner(), screens.into_inner());
    assert_eq!(
        failed,
        0,
        "of {} {name} runs with {screens} outputs",
        runs.len()
    );
    println!("{name}: {} runs, {screens} outputs", runs.len());
}

fn packed_contract() -> Contract {
    Contract::read(&Path::new(CRATE).join("data").join(CONTRACT_DATA)).unwrap()
}

#[test]
fn contract_viewer_shows_the_recorded_screens() {
    // The Python program does not know the custom sheets.
    let contract = Contract {
        custom: Custom::default(),
        ..packed_contract()
    };
    let root = resolve(&Path::new(CRATE).join("../.."));
    compare("contract", &golden("contract.jsonl"), |run| {
        let args = run.args.iter().map(|arg| match arg.strip_prefix('$') {
            Some(name) => fixture(name).to_string_lossy().into_owned(),
            None => arg.clone(),
        });
        let args = ContractArgs::parse_from(["viewer".to_owned()].into_iter().chain(args));
        play(run, args.program(&root, Ok(contract.clone()), run.columns))
    });
}

/// A folder like the original repository: the reviewed sheets and, by `setup`, more files.
fn inspector_folder(setup: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(setup.replace(' ', "-"));
    let _ = std::fs::remove_dir_all(&root);
    let maps = root.join("docs/research/ascii/semantic_maps");
    let sheets = root.join("assets/sprites");
    for folder in [&maps, &sheets, &root.join("output")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let source = Path::new(CRATE).join("../..");
    let copy = |from: &str, to: &str| {
        std::fs::copy(source.join("assets/sprites").join(from), sheets.join(to)).unwrap();
    };
    for layer in packed_contract()
        .layers
        .iter()
        .filter(|layer| layer.index == 0)
    {
        copy(
            &format!("{}.xp", layer.sheet),
            &format!("{}.xp", layer.sheet),
        );
    }
    match setup {
        "body map" => {
            let to = root.join("output/player-1100-anchors_body_map.xp");
            std::fs::copy(fixture("body_map.xp"), to).unwrap();
        }
        "skins" => {
            copy("attack-0111.xp", "player-attack-1.xp");
            copy("player-0101.xp", "player-attack-2.xp");
            copy("player-1112.xp", "player-mounted-rider.xp");
            copy("player-0000.xp", "player-mounted-rider-low.xp");
            std::fs::copy(fixture("player-rider.json"), maps.join("player-rider.json")).unwrap();
            let data = UvData::read(&Path::new(CRATE).join("data").join(INSPECTOR_DATA)).unwrap();
            let cards: Vec<String> = data.cards.iter().map(ToString::to_string).collect();
            std::fs::write(maps.join("layer_evidence_cards.jsonl"), cards.join("\n")).unwrap();
        }
        _ => {}
    }
    resolve(&root)
}

#[test]
fn inspector_shows_the_recorded_screens() {
    let roots = ["sheets", "body map", "skins"].map(|setup| (setup, inspector_folder(setup)));
    compare("body", &golden("body.jsonl"), |run| {
        let (_, root) = roots.iter().find(|(setup, _)| *setup == run.setup).unwrap();
        // The regions of player-1100 are packed; without arguments they are what is shown.
        let args: Vec<String> = match run.args.last().unwrap() {
            last if !last.ends_with("player-1100-anchors.json") => {
                let folder = format!("{}{}", root.display(), std::path::MAIN_SEPARATOR);
                run.args
                    .iter()
                    .map(|arg| arg.replace('@', &folder))
                    .collect()
            }
            last if last.starts_with("--anchor-once") => vec!["--once".to_owned()],
            _ => Vec::new(),
        };
        let args = InspectorArgs::parse_from(["viewer".to_owned()].into_iter().chain(args));
        let (code, outputs) = play(run, args.program(root, run.columns));
        (
            code,
            outputs.iter().map(|text| normal(text, root)).collect(),
        )
    });
}
