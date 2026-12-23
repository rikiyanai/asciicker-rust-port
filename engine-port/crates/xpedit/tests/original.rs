//! What the original sprite editor did with every sheet in random scripts, see
//! `scripts/record_reference.py`, done again with this one.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use asciicker_editor::canvas::Rect;
use asciicker_viewer::root;
use asciicker_viewer::sheet::{Cell, Rgb, Sheet};
use asciicker_xpedit::app::App;
use asciicker_xpedit::cells::{CellEditor, Tool};
use asciicker_xpedit::edit::{Parts, spanning};
use asciicker_xpedit::frames::Grid;
use asciicker_xpedit::picture::{GLYPH, View};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The window is as large as the sheet needs; it matters only for the place of cell windows.
const WINDOW: [i32; 2] = [120, 80];
const THREADS: usize = 4;

#[derive(Deserialize)]
struct Run {
    sheet: String,
    steps: Vec<(Vec<Value>, State)>,
    pictures: Pictures,
    #[serde(default)]
    commands: Vec<(Value, Value)>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct State {
    cells: String,
    selection: Option<[i32; 4]>,
    editor: Option<Editor>,
}

/// Layer, angle, frame, tool, selection and brush.
type Editor = (
    usize,
    usize,
    usize,
    String,
    Option<[i32; 4]>,
    (u32, Rgb, Rgb),
);

#[derive(Deserialize)]
struct Pictures {
    visible: Vec<bool>,
    sheet: Value,
    frame: Option<Value>,
}

fn digest(bytes: &[u8]) -> String {
    short(Sha256::new_with_prefix(bytes))
}

fn short(hash: Sha256) -> String {
    format!("{:x}", hash.finalize())[..12].into()
}

fn digest_cells(sheet: &Sheet) -> String {
    let mut bytes = Vec::new();
    for layer in &sheet.layers {
        bytes.extend(format!("{} {} ", layer.width, layer.height).bytes());
        // By rows; the file has them by columns.
        for y in 0..layer.height {
            for x in 0..layer.width {
                let cell = layer.get(x, y).expect("a cell of the layer");
                bytes.push(cell.glyph.try_into().expect("a glyph of the font"));
                bytes.extend(cell.fg);
                bytes.extend(cell.bg);
            }
        }
    }
    digest(&bytes)
}

/// By rows, because the largest sheets need hundreds of megabytes.
fn digest_view(view: View) -> Value {
    let [w, h] = view.size();
    let mut hash = Sha256::new();
    for y in 0..h {
        hash.update(view.part([0, y], [w, 1], [w, 1]).pixels.as_flattened());
    }
    json!([w, h, short(hash)])
}

fn corners(area: Rect) -> [i32; 4] {
    [area.x, area.y, area.x + area.w - 1, area.y + area.h - 1]
}

fn tool(name: &str) -> Tool {
    match name {
        "paint" => Tool::Paint,
        "half" => Tool::HalfBlock,
        "dropper" => Tool::Dropper,
        "select" => Tool::Select,
        "eraser" => Tool::Eraser,
        "replace" => Tool::Recolor,
        _ => panic!("tool {name}"),
    }
}

fn state(app: &App) -> State {
    let editor = |editor: &CellEditor| {
        let names = ["paint", "half", "dropper", "select", "eraser", "replace"];
        let name = names.into_iter().find(|name| tool(name) == editor.tool);
        let Cell { glyph, fg, bg } = editor.brush;
        (
            editor.layer,
            editor.angle,
            editor.column,
            name.unwrap_or_default().into(),
            editor.selection.map(corners),
            (glyph, fg, bg),
        )
    };
    State {
        cells: digest_cells(app.document.as_ref().expect("a sheet").sheet()),
        selection: app.selection.map(corners),
        editor: app.editors.last().map(editor),
    }
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).expect("a step of the reference")
}

fn parts(is_used: [bool; 3], (glyph, fg, bg): (u32, Rgb, Rgb)) -> Parts {
    Parts {
        glyph: is_used[0].then_some(glyph),
        fg: is_used[1].then_some(fg),
        bg: is_used[2].then_some(bg),
    }
}

/// Fill or replace; the original wants at least one part, which its dialog asks for here too.
fn change_selection(app: &mut App, parts: [Parts; 2], said: &Value) {
    if parts.contains(&Parts::default()) {
        assert!(
            said.as_str()
                .is_some_and(|said| said.starts_with("Check at least"))
        );
        return;
    }
    let [find, with] = parts;
    app.replace_in_selection(find, with)
        .expect("a layer to edit");
    assert_eq!(app.message, *said);
}

fn act(app: &mut App, step: &[Value]) {
    let name = step[0].as_str().expect("the name of a step");
    match name {
        "layer" => app.layer = read(&step[1]),
        "zoom" => app.zoom = read(&step[1]),
        "select" => {
            if !app.is_selecting {
                app.toggle_selecting();
            }
            let way: Vec<[i32; 2]> = read(&step[1]);
            app.selection = Some(spanning(way[0], way[way.len() - 1]));
        }
        "undo" => app.undo(),
        "redo" => app.redo(),
        "escape" => app.clear_selection(),
        "rotate" => app.rotate_selection(read(&step[1])),
        "fill" => {
            let with = parts(read(&step[1]), read(&step[2]));
            if with.is_empty() {
                assert!(
                    step[3]
                        .as_str()
                        .is_some_and(|said| said.starts_with("Check at least"))
                );
            } else {
                app.fill_selection(with).expect("a layer to edit");
                assert_eq!(app.message, step[3]);
            }
        }
        "replace" => {
            let is_used = read(&step[1]);
            let both = [&step[2], &step[3]].map(|values| parts(is_used, read(values)));
            change_selection(app, both, &step[4]);
        }
        "cells" => {
            if app.is_selecting {
                app.toggle_selecting();
            }
            app.open_cells(read(&step[1]), WINDOW);
        }
        "close" => drop(app.editors.pop()),
        _ => act_in_cells(app, name, &step[1..]),
    }
}

fn act_in_cells(app: &mut App, name: &str, values: &[Value]) {
    let document = app.document.as_mut().expect("a sheet");
    let grid = Grid::of(document.sheet()).expect("frames");
    let editor = app.editors.last_mut().expect("a cell window");
    match name {
        "tool" => editor.choose_tool(tool(&read::<String>(&values[0]))),
        "glyph" => editor.brush.glyph = read(&values[0]),
        "color" if values[0] == "fg" => editor.brush.fg = read(&values[1]),
        "color" => editor.brush.bg = read(&values[1]),
        "navigate" => {
            let [angles, columns] = read(&values[0]);
            editor.navigate(&grid, angles, columns);
        }
        "copy" => editor.copy(document, &grid),
        "paste" => editor.paste(document, &grid).expect("a layer to edit"),
        "draw" => {
            let way: Vec<[i32; 2]> = read(&values[0]);
            editor
                .press(document, &grid, way[0])
                .expect("a layer to edit");
            for &at in &way[1..] {
                editor.drag(document, &grid, at).expect("a layer to edit");
            }
        }
        _ => panic!("step {name}"),
    }
}

/// Pictures as in the reference: size and hash of the pixels.
fn without_png(value: &mut Value) {
    match value {
        Value::Array(list) => list.iter_mut().for_each(without_png),
        Value::Object(map) => {
            for (key, value) in map {
                match (key.as_str(), &value) {
                    ("image_png_b64", Value::String(text)) => {
                        let png = BASE64_STANDARD.decode(text).expect("base64");
                        let image = image::load_from_memory(&png).expect("a picture").to_rgb8();
                        *value = json!([image.width(), image.height(), digest(image.as_raw())]);
                    }
                    ("filepath", Value::String(path)) => {
                        let name = Path::new(path).file_name().and_then(|name| name.to_str());
                        *value = json!(name);
                    }
                    _ => without_png(value),
                }
            }
        }
        _ => {}
    }
}

/// Whether both are the same, apart from the last digits of numbers.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            let [a, b] = [a, b].map(|number| number.as_f64().unwrap_or(f64::NAN));
            (a - b).abs() < 1e-9 * a.abs().max(1.0)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

fn check(run: &Run) {
    let mut app = App::new();
    let path = root().join("assets/sprites").join(&run.sheet);
    app.open(&path).expect("a sheet");
    app.document.as_mut().expect("a sheet").locked.clear();
    app.layer = 1;
    for (i, (step, expected)) in run.steps.iter().enumerate() {
        act(&mut app, step);
        assert_eq!(state(&app), *expected, "{} step {i}: {step:?}", run.sheet);
    }

    let pictures = &run.pictures;
    app.visible.clone_from(&pictures.visible);
    let sheet = app.document.as_ref().expect("a sheet").sheet();
    let view = View::new(sheet, &app.visible);
    let shown = digest_view(view);
    assert_eq!(shown, pictures.sheet, "{}", run.sheet);
    if let Some(expected) = &pictures.frame {
        let grid = Grid::of(sheet).expect("frames");
        let editor = app.editors.last().expect("a cell window");
        let corner = [editor.column * grid.frame[0], editor.angle * grid.frame[1]];
        let view = View::of_frame(sheet, &app.visible, corner);
        let [from, part] = [corner, grid.frame].map(|cells| cells.map(|v| v * GLYPH));
        let picture = view.part(from, part, grid.frame.map(|size| size * 32));
        let shown = json!([
            picture.size[0],
            picture.size[1],
            digest(picture.pixels.as_flattened())
        ]);
        assert_eq!(shown, *expected, "{}", run.sheet);
    }
    for (command, expected) in &run.commands {
        let mut answer = app.answer(command);
        without_png(&mut answer);
        assert!(
            same(&answer, expected),
            "{} {command}\n{answer}\n{expected}",
            run.sheet
        );
    }
}

#[test]
fn does_what_the_original_did() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/edits.jsonl.gz");
    let lines = BufReader::new(GzDecoder::new(File::open(golden).expect("the reference"))).lines();
    let lines = Mutex::new(lines);
    let next = || lines.lock().expect("no other thread failed").next();
    let count = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                while let Some(line) = next() {
                    let run = serde_json::from_str(&line.expect("a line")).expect("a run");
                    check(&run);
                    count.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    assert_eq!(count.into_inner(), 214);
}
