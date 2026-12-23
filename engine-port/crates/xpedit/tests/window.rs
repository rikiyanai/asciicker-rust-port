//! The window as a user has it: the mouse and the keys go in, glyphs and pixels come out.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use asciicker_editor::canvas::Rect;
use asciicker_editor::widgets::{Input, Key};
use asciicker_viewer::root;
use asciicker_viewer::sheet::{MAGENTA, Sheet};
use asciicker_xpedit::app::App;
use asciicker_xpedit::cells::Tool;
use asciicker_xpedit::edit::ERASED;
use asciicker_xpedit::picture::GLYPH;
use asciicker_xpedit::server::listen;
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

const SIZE: [i32; 2] = [116, 75];
/// Where the sheet starts in the window.
const SHEET: [i32; 2] = [24, 2];

struct Hand {
    app: App,
    input: Input,
}

impl Hand {
    fn new(sheet: &str) -> Self {
        let mut app = App::new();
        app.open(&root().join("assets/sprites").join(sheet))
            .expect("a sheet");
        let input = Input {
            size: SIZE,
            cell: [GLYPH as i32; 2],
            ..Input::default()
        };
        let mut hand = Self { app, input };
        hand.frame();
        hand
    }

    fn frame(&mut self) {
        // Two clicks are not a double click unless they are meant to be one.
        self.input.time += 1.0;
        self.app.frame(self.input.clone());
        self.input.keys.clear();
        self.input.text.clear();
    }

    fn move_to(&mut self, [x, y]: [i32; 2]) {
        self.input.mouse = Some([x as f32 + 0.5, y as f32 + 0.5]);
        self.frame();
    }

    fn drag(&mut self, way: &[[i32; 2]]) {
        for (i, &at) in way.iter().enumerate() {
            self.move_to(at);
            if i == 0 {
                self.input.left = true;
                self.frame();
            }
        }
        self.input.left = false;
        self.frame();
    }

    fn double_click(&mut self, at: [i32; 2]) {
        self.move_to(at);
        for left in [true, false, true, false] {
            self.input.left = left;
            self.input.time += 0.05;
            self.app.frame(self.input.clone());
        }
        self.frame();
    }

    /// The rows of the window as text.
    fn rows(&self) -> Vec<String> {
        let glyph = |cell: &Option<asciicker_editor::canvas::Cell>| {
            let glyph = cell.and_then(|cell| u8::try_from(cell.glyph).ok());
            char::from(glyph.filter(u8::is_ascii_graphic).unwrap_or(b' '))
        };
        let cells = self.app.ui.canvas.cells();
        cells
            .chunks(SIZE[0] as usize)
            .map(|row| row.iter().map(glyph).collect())
            .collect()
    }

    fn find(&self, text: &str) -> Option<[i32; 2]> {
        let rows = self.rows();
        (0..)
            .zip(&rows)
            .find_map(|(y, row)| Some([row.find(text)? as i32, y]))
    }

    fn click(&mut self, text: &str) {
        let Some([x, y]) = self.find(text) else {
            panic!("no {text} in\n{}", self.rows().join("\n"));
        };
        let glyph = GLYPH as i32;
        self.drag(&[[x * glyph + 1, y * glyph + 1]]);
    }

    fn key(&mut self, key: Key) {
        self.input.keys.push(key);
        self.frame();
    }

    fn ctrl(&mut self, letter: char) {
        self.input.ctrl = true;
        self.key(Key::Letter(letter));
        self.input.ctrl = false;
    }

    fn sheet(&self) -> &Sheet {
        self.app.document.as_ref().expect("a sheet").sheet()
    }
}

/// The pixel in the middle of a cell of the sheet with zoom 2.
fn on_sheet([x, y]: [i32; 2]) -> [i32; 2] {
    let glyph = GLYPH as i32;
    [
        SHEET[0] * glyph + (2 * x + 1) * glyph,
        SHEET[1] * glyph + (2 * y + 1) * glyph,
    ]
}

fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("xpedit-window-{}-{name}", std::process::id()))
}

#[test]
fn selects_rotates_and_replaces_on_the_sheet() {
    let mut hand = Hand::new("player-nude.xp");
    let before = hand.sheet().clone();
    hand.click("Select");
    hand.drag(&[on_sheet([5, 4]), on_sheet([9, 9]), on_sheet([2, 3])]);
    assert_eq!(hand.app.selection, Some(Rect::new(2, 3, 4, 2)));
    hand.ctrl('r');
    assert_eq!(hand.app.selection, Some(Rect::new(2, 3, 2, 4)));

    hand.click("Fill Selection");
    hand.click(" Fill  ");
    assert_eq!(hand.app.message, "Filled 8 cells.");
    let cell = hand.sheet().layers[2].cell(3, 6);
    assert_eq!((cell.fg, cell.bg), ([255; 3], [0; 3]));

    hand.click("Undo");
    hand.ctrl('z');
    assert_eq!(hand.sheet(), &before);
    hand.key(Key::Escape);
    assert_eq!(hand.app.selection, None);
}

#[test]
fn edits_the_cells_of_a_frame() {
    let mut hand = Hand::new("wolfie-0000.xp");
    hand.click("Unlock metadata");
    let before = hand.sheet().clone();
    hand.double_click(on_sheet([3, 2]));
    assert_eq!(hand.app.editors.len(), 1);
    assert!(hand.find("Editing Layer 2 - A0 F0").is_some());

    // The cells are below the last header, 32 pixels each.
    let [x, y] = hand.find("Colors").expect("the cell window");
    let corner = [(x - 2) * GLYPH as i32, (y + 1) * GLYPH as i32];
    let cell = |[x, y]: [i32; 2]| [corner[0] + x * 32 + 16, corner[1] + y * 32 + 16];
    hand.drag(&[cell([0, 0]), cell([1, 0])]);
    for x in [0, 1] {
        assert_eq!(hand.sheet().layers[2].cell(x, 0).glyph, u32::from('@'));
    }

    hand.key(Key::Letter('s'));
    assert_eq!(hand.app.editors[0].tool, Tool::Select);
    hand.drag(&[cell([0, 0]), cell([1, 1])]);
    hand.ctrl('c');
    hand.drag(&[cell([2, 2])]);
    hand.ctrl('v');
    let copied = hand.sheet().layers[2].clone();
    assert_eq!(copied.cell(3, 2), copied.cell(1, 0));

    hand.key(Key::Letter('e'));
    hand.drag(&[cell([0, 0])]);
    assert_eq!(hand.sheet().layers[2].cell(0, 0).bg, MAGENTA);

    hand.click("> Next Frame");
    assert!(hand.find("Editing Layer 2 - A0 F1").is_some());
    for _ in 0..3 {
        hand.ctrl('z');
    }
    assert_eq!(hand.sheet(), &before);
    hand.click("[x]");
    hand.click("[x]");
}

#[test]
fn asks_before_changes_are_lost() {
    let mut hand = Hand::new("asciicker.xp");
    let path = temporary("asks.xp");
    let document = hand.app.document.as_mut().expect("a sheet");
    document.save(&path).expect("saved");
    document.begin();
    document
        .edit_layer(2, |layer| layer.set(0, 0, ERASED))
        .expect("a layer to edit");
    hand.click("Exit");
    assert!(!hand.app.quit);
    assert!(hand.find("has unsaved changes").is_some());
    hand.click("Cancel");
    hand.ctrl('s');
    assert_eq!(&Sheet::read(&path).expect("a sheet"), hand.sheet());
    hand.click("Exit");
    assert!(hand.app.quit);
    fs::remove_file(&path).expect("the file of the test");
}

#[test]
fn plays_an_animation_and_browses_sheets() {
    let mut hand = Hand::new("player-0000.xp");
    assert_eq!(hand.app.next_change(), None);
    hand.click("Walk");
    assert!(hand.app.next_change().is_some());
    let first = hand.app.pixels();
    hand.frame();
    assert_ne!(first.pixels, hand.app.pixels().pixels);
    hand.click("Stop");
    assert_eq!(hand.app.next_change(), None);

    hand.click("Browse XP Files");
    for _ in 0..40 {
        hand.frame();
    }
    assert!(hand.find("Loaded 2").is_some());
    let [x, y] = hand.find("asciicker.xp").expect("a thumbnail");
    hand.double_click([x, y - 4].map(|v| v * GLYPH as i32));
    assert!(
        hand.app.title().ends_with("asciicker.xp"),
        "{}",
        hand.app.title()
    );
}

#[test]
fn imports_an_image() {
    let path = temporary("image.png");
    let color = |x: u32, y: u32| {
        Rgba([
            x as u8 * 4,
            y as u8 * 4,
            90,
            if x > 7 && y > 7 { 255 } else { 0 },
        ])
    };
    RgbaImage::from_fn(41, 40, color)
        .save(&path)
        .expect("an image");
    let mut hand = Hand::new("asciicker.xp");
    hand.click("Import PNG");
    // Write the path in place of the folder.
    hand.click("sprites");
    hand.key(Key::End);
    hand.input.keys = vec![Key::Backspace; 300];
    hand.frame();
    hand.input.text = path.display().to_string();
    hand.frame();
    hand.key(Key::Enter);
    hand.frame();
    assert!(
        hand.find("Dimensions: 41 x 40 px").is_some(),
        "{}",
        hand.rows().join("\n")
    );
    // Not the button of the toolbar.
    hand.click(" Import  ");
    for _ in 0..600 {
        hand.frame();
        if hand.find("Dimensions").is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let atlas = hand.sheet().atlas().expect("metadata");
    assert_eq!((atlas.angles, atlas.animations), (1, vec![1]));
    // It has no file yet.
    assert!(hand.app.title().ends_with('*'), "{}", hand.app.title());
    fs::remove_file(&path).expect("the file of the test");
}

#[test]
fn answers_other_programs() {
    let mut app = App::new();
    app.open(&root().join("assets/sprites/player-0000.xp"))
        .expect("a sheet");
    let (requests, address) = listen(0, || {}).expect("a free port");
    assert!(address.ip().is_loopback());
    let ask = move |parts: &[&str]| -> Value {
        let mut stream = TcpStream::connect(address).expect("the server");
        for part in parts {
            stream.write_all(part.as_bytes()).expect("sent");
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        serde_json::from_str(&answer).expect("JSON")
    };
    let client = std::thread::spawn(move || {
        [
            ask(&[r#"{"type":"get_state"}"#]),
            // A command may come in pieces.
            ask(&[
                r#"{"type":"get_preview_"#,
                r#"frame","include_image":false}"#,
            ]),
            ask(&["nonsense"]),
        ]
    });
    for _ in 0..2 {
        let request = requests
            .recv_timeout(Duration::from_secs(10))
            .expect("a request");
        let answer = app.answer(&request.command);
        request.answer(answer);
    }
    let [state, frame, nonsense] = client.join().expect("the client");
    assert_eq!(state["status"], "loaded");
    assert_eq!(
        state["metadata"],
        json!({"angles": 8, "projs": 2, "anims": [1, 8]})
    );
    assert_eq!(frame["data"]["frame"]["anim_length"], 1);
    assert!(nonsense["error"].is_string());
}
