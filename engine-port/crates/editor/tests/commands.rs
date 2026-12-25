//! Runs the scripts in tests/scripts and compares the maps and answers with those of the C++
//! editor, recorded by scripts/cp437_reference/record_editor.sh.
//!
//! With EDITOR_OUT set to a folder the maps are kept there. The BUILD_DIR of the recorder has
//! those of C++, to look for the differences.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use asciicker_editor::assets::Library;
use asciicker_editor::automatic::Rule;
use asciicker_editor::brush::{Brush, Limit, Paint, Shape};
use asciicker_editor::math::FastRand;
use asciicker_editor::placing::{self, ITEMS, MeshPlacing};
use asciicker_editor::scan::Scan;
use asciicker_editor::session::Editor;
use asciicker_editor::themes::Themes;
use asciicker_editor::window::NoWindow;
use asciicker_sim::a3d::{Instance, Map};

const SHAPES: [Shape; 3] = [Shape::Gaussian, Shape::Square, Shape::Noise];

fn folder(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn flag(args: &mut Scan) -> bool {
    args.int().unwrap() != 0
}

fn shape(args: &mut Scan) -> Shape {
    SHAPES[args.int().unwrap() as usize]
}

fn rule(args: &mut Scan) -> Rule {
    let mode = args.int().unwrap();
    let slope = args.double().unwrap();
    if mode == 0 {
        Rule::Steeper(slope)
    } else {
        Rule::Height(0.0, 0.0)
    }
}

/// What the C++ editor only does with the mouse or its panels. See record_editor.cpp.
fn run(editor: &mut Editor, line: &str) {
    let args = &mut Scan::new(line);
    let Editor {
        document, random, ..
    } = editor;
    match args.word().unwrap() {
        "!seed" => *random = FastRand::new(args.int().unwrap()),
        "!stamp" => {
            let [x, y] = args.doubles().unwrap();
            let [radius, strength] = args.floats().unwrap();
            let shape = shape(args);
            let [mode, limited, limit] = args.ints().unwrap();
            let brush = Brush {
                shape,
                radius,
                strength,
                limit: (limited != 0).then_some(limit),
            };
            if mode == 1 {
                document.sculpt(&brush, x, y, random);
            } else {
                document.smooth(&brush, x, y);
            }
        }
        "!paint" => {
            let [kind, value] = args.ints().unwrap();
            let at = args.doubles().unwrap();
            let radius = args.float().unwrap();
            let shape = shape(args);
            let side = args.int().unwrap();
            let z = args.double().unwrap();
            let paint = if kind == 2 {
                Paint::Material(value as u8)
            } else {
                Paint::Elevation(value != 0)
            };
            let brush = Brush {
                shape,
                radius,
                ..Brush::default()
            };
            let limit = match side {
                0 => None,
                1 => Some(Limit::From(z)),
                _ => Some(Limit::Below(z)),
            };
            document.paint(paint, &brush, limit, at, random);
        }
        "!elevate" => {
            let mut rule = rule(args);
            if let Rule::Height(low, high) = &mut rule {
                (*low, *high) = (args.double().unwrap(), f64::INFINITY);
            } else {
                args.int();
            }
            document.elevate_by(rule, flag(args));
        }
        "!clear_elevation" => document.clear_elevation(),
        "!texture" => {
            let mut rule = rule(args);
            let [from, to] = args.doubles().unwrap();
            if let Rule::Height(low, high) = &mut rule {
                (*low, *high) = (from, to);
            }
            document.texture_by(rule, args.int().unwrap() as u8, true);
        }
        "!raise" => {
            let [by, limited, limit] = args.ints().unwrap();
            editor.raise(by, (limited != 0).then_some(limit));
        }
        "!mesh" => {
            let name = args.word().unwrap();
            let at = args.doubles().unwrap();
            let normal = args.doubles().unwrap();
            let placing = MeshPlacing {
                scale: args.floats().unwrap(),
                scale_random: args.floats().unwrap(),
                turn: args.float().unwrap(),
                turn_random: args.float().unwrap(),
                lean: args.floats().unwrap(),
                lean_random: args.floats().unwrap(),
                align: args.float().unwrap(),
                height: args.float().unwrap(),
            };
            let tm = placing.matrix(at, normal, random);
            editor.place(placing::mesh(name, "", tm, -1));
        }
        "!sprite" => {
            let name = args.word().unwrap().to_string();
            let at = args.doubles().unwrap();
            editor.set_sprite(Some(name.clone()));
            let mut placing = editor.sprite_placing[&name];
            placing.random_anim = flag(args);
            placing.random_frame = flag(args);
            placing.random_yaw = flag(args);
            placing.height = args.float().unwrap();
            let sprite = editor.document.library.sprite(&name).unwrap();
            let instance = placing.instance(&name, &sprite, at, &mut editor.random);
            editor.place(instance);
        }
        "!item" => {
            let index = args.int().unwrap() as usize;
            editor.place(ITEMS[index].instance(args.doubles().unwrap()));
        }
        "!theme" => {
            let theme = args.int().unwrap() as usize;
            Themes::default().toggle(document, theme, 0);
        }
        "!row" => {
            let what = args.word().unwrap();
            let [id, row] = args.ints().unwrap().map(|v: i32| v as usize);
            document.edit_material(id, |material| match what {
                "left" => material.rotate(row, false),
                "right" => material.rotate(row, true),
                _ => {
                    let foreground = flag(args);
                    let original = material.cells[row];
                    material.set_peak(row, &original, foreground, args.float().unwrap());
                }
            });
        }
        "!glyph" => {
            let [id, row, shade] = args.ints().unwrap().map(|v: i32| v as usize);
            let glyph = args.int().unwrap() as u32;
            document.edit_material(id, |material| material.set_glyph(row, shade, glyph));
        }
        "!undo" => editor.undo(args.int().unwrap() as usize),
        "!undo_all" => {
            while editor.document.history.can_undo() {
                editor.undo(0);
            }
        }
        "!redo_all" => {
            while editor.document.history.can_redo() {
                editor.redo(0);
            }
        }
        "!new" => editor.clear(),
        other => panic!("unknown: {other}"),
    }
}

/// The answers without what C++ writes for its developers and without its line breaks in
/// wrong places.
fn answers(text: &str) -> Vec<String> {
    const LOGS: [&str; 10] = [
        "[EDITOR]",
        "[FL",
        "[SPRITE",
        "[Material]",
        "[RebuildWorld]",
        "[LoadSprite]",
        "[SaveWorld]",
        "[Test] Running script",
        "[Test] Script execution complete",
        "'",
    ];
    let lines = text.lines().filter(|line| !line.is_empty());
    let lines = lines.filter(|line| !LOGS.iter().any(|log| line.starts_with(log)));
    lines
        .map(|line| {
            let line = line.split(". line='").next().unwrap_or_default();
            // Names of the instances for DUMP_MATRIX, in C++ where they are in memory.
            if line.starts_with(r#"      "id": ""#) {
                return String::new();
            }
            // C++ forgets to escape it.
            line.replace(r#""glyph_char": "\","#, r#""glyph_char": "\\","#)
        })
        .collect()
}

fn unpack(path: &Path) -> Vec<u8> {
    let file = std::fs::File::open(path).unwrap();
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut data)
        .unwrap();
    data
}

fn hash(data: &[u8]) -> String {
    let start = 0xcbf29ce484222325u64;
    let hash = data.iter().fold(start, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x} {}", data.len())
}

/// The map with the matrices of its meshes as C++ wrote them (`places`, one in each line), where
/// they differ by less than what sines leave of a zero. Every system rounds these differently.
/// The numbers are from the map with the hash in maps.txt; everything else has to give that hash.
fn with_places_of_cpp(map: &[u8], places: &str) -> Vec<u8> {
    const ROUNDING: f64 = 1e-12;
    let mut map = Map::read(map).unwrap();
    let matrices = map
        .instances
        .iter_mut()
        .filter_map(|instance| match instance {
            Instance::Mesh { tm, .. } => Some(tm),
            _ => None,
        });
    for (matrix, line) in matrices.zip(places.lines()) {
        for (value, expected) in matrix.iter_mut().zip(line.split(' ')) {
            let expected: f64 = expected.parse().unwrap();
            if (*value - expected).abs() < ROUNDING {
                *value = expected;
            }
        }
    }
    map.write().unwrap()
}

#[test]
fn only_rounding_is_forgiven() {
    let assets = folder("../../assets/a3d/game_map_y8.a3d");
    let Ok(file) = std::fs::read(assets) else {
        return;
    };
    let mut map = Map::read(&file).unwrap();
    let is_mesh = |instance: &Instance| matches!(instance, Instance::Mesh { .. });
    let first = map.instances.iter().position(is_mesh).unwrap();
    let Instance::Mesh { tm, .. } = &map.instances[first] else {
        unreachable!();
    };
    let original = *tm;
    let places = original.map(|value| value.to_string()).join(" ");
    for (moved, is_forgiven) in [(1e-15, true), (1e-6, false)] {
        let Instance::Mesh { tm, .. } = &mut map.instances[first] else {
            unreachable!();
        };
        *tm = original;
        tm[4] += moved;
        assert_ne!(tm[4], original[4]);
        let compared = with_places_of_cpp(&map.write().unwrap(), &places);
        assert_eq!(compared == file, is_forgiven, "{moved}");
    }
}

fn check(name: &str) {
    let assets = folder("../../assets");
    let needed = ["a3d/game_map_y8.a3d", "more_sprites/desert_plants.xp"];
    if !needed.iter().all(|file| assets.join(file).exists()) {
        eprintln!("skipped: run scripts/fetch_assets.sh first");
        return;
    }
    let kept = std::env::var_os("EDITOR_OUT").map(PathBuf::from);
    let base = kept.unwrap_or_else(|| std::env::temp_dir().join("asciicker-editor-tests"));
    let out = base.join(name);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let out_text = out.to_str().unwrap().replace('\\', "/");

    let script = std::fs::read_to_string(folder("tests/scripts").join(format!("{name}.txt")));
    let mut editor = Editor::new(Library::new(&assets));
    editor.random = FastRand::new(1);
    let mut text = String::new();
    // Git may write the files with the line ends of Windows.
    let script = script.unwrap().replace("\r\n", "\n");
    // The rest is for --test-script.
    let (script, test_script) = script.split_once("!test_script\n").unwrap_or((&script, ""));
    let insert_paths = |text: &str| {
        text.replace("$OUT", &out_text)
            .replace("$ASSETS", assets.to_str().unwrap())
    };
    for line in script.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = insert_paths(line);
        if line.starts_with('!') {
            run(&mut editor, &line);
        } else {
            text += &editor.command(&line, &mut NoWindow).unwrap();
        }
    }
    editor.run_test_script(&insert_paths(test_script), |line| {
        text += &format!("[Test] {line}\n");
    });
    let text = text
        .replace(&out_text, "$OUT")
        .replace(assets.to_str().unwrap(), "$ASSETS");
    std::fs::write(out.join("out.txt"), &text).unwrap();

    let golden = folder("tests/golden");
    let expected = String::from_utf8(unpack(&golden.join(format!("{name}.txt.gz")))).unwrap();
    let mut wrong = Vec::new();
    let maps = std::fs::read_to_string(golden.join("maps.txt")).unwrap();
    let maps: BTreeMap<&str, &str> = maps
        .lines()
        .filter_map(|line| line.split_once(": "))
        .collect();
    for (map, expected) in maps {
        if let Some(map) = map.strip_prefix(&format!("{name}/")) {
            let file = std::fs::read(out.join(map)).unwrap();
            let mut found = hash(&file);
            let places = golden.join(format!("{name}_{map}.places.txt"));
            if found != expected
                && let Ok(places) = std::fs::read_to_string(places)
            {
                found = hash(&with_places_of_cpp(&file, &places));
            }
            if found != expected {
                wrong.push(format!("{map}: {found} instead of {expected}"));
            }
        }
    }
    let (found, expected) = (answers(&text), answers(&expected));
    for i in 0..found.len().max(expected.len()) {
        let (found, expected) = (found.get(i), expected.get(i));
        // Rust also tells why something failed.
        let same = match (found, expected) {
            (Some(found), Some(expected)) if expected.starts_with("[MCP] Error") => {
                found.starts_with(expected.as_str())
            }
            _ => found == expected,
        };
        if !same {
            wrong.push(format!("line {i}:\n  Rust {found:?}\n  C++  {expected:?}"));
            break;
        }
    }
    assert!(wrong.is_empty(), "{name}:\n{}", wrong.join("\n"));
}

macro_rules! scripts {
    ($($name:ident)*) => { $(#[test] fn $name() { check(stringify!($name)); })* };
}

scripts! { bake game_map game_map_objects generators instances materials merge more_sprites paint patches sculpt sprites test_script undo view }
