//! Compares the menus, the talk box, the on-screen keyboard and the gamepad screen with
//! the C++ "Classic CP437" runtime. `scripts/cp437_reference/record_menu.cpp` made the
//! recordings.

#[path = "common/ui_recording.rs"]
mod ui_recording;

use std::io::Read;

use asciicker_engine::input::keyboard::Cap;
use asciicker_engine::input::{Cursor, OnScreenKeyboard};
use asciicker_engine::ui::keyboard::{KeyboardLook, KeyboardPainter};
use asciicker_engine::ui::talkbox::TalkBox;
use ui_recording::compare;

/// Do every step of a recording and compare the state after it.
fn follow(recording: &str, mut step: impl FnMut(&[&str]) -> Option<String>) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/cp437_ui");
    let file = std::fs::File::open(format!("{dir}/{recording}.txt.gz")).unwrap();
    let mut text = String::new();
    let mut unpacked = flate2::read::GzDecoder::new(file);
    unpacked.read_to_string(&mut text).unwrap();
    assert!(!text.is_empty());
    for (i, line) in text.lines().enumerate() {
        let (event, expected) = line.split_once(" = ").unwrap();
        let words: Vec<&str> = event.split(' ').collect();
        if let Some(state) = step(&words) {
            assert_eq!(state, expected, "{recording}, step {}: {event}", i + 1);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    match bytes {
        [] => "-".into(),
        _ => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
    }
}

#[test]
fn the_talk_box_is_edited_like_in_cpp() {
    let mut talk = TalkBox::default();
    follow("talk_box", |words| {
        let code: u8 = words[1].parse().unwrap();
        let is_input = words[0] == "input";
        let mut done = true;
        if is_input {
            done = talk.input(code);
        } else {
            talk.move_cursor(match code {
                10 => Cursor::Left,
                11 => Cursor::Right,
                16 => Cursor::Up,
                17 => Cursor::Down,
                18 => Cursor::LineStart,
                19 => Cursor::LineEnd,
                20 => Cursor::TextStart,
                _ => Cursor::TextEnd,
            });
        }
        let [x, y] = talk.cursor_xy();
        let [width, height] = talk.size();
        let text = match is_input {
            true => hex(talk.text()),
            false => String::new(),
        };
        let cursor = talk.cursor();
        Some(format!(
            "{} {cursor} {x} {y} {width} {height} {text}",
            done as u8
        ))
    });
}

#[test]
fn the_talk_box_looks_like_in_cpp() {
    let texts: [&[u8]; 13] = [
        b"",
        b"a",
        b"Hello, world",
        b"word by word it goes on until the line is full and then it goes on below",
        b"averyveryverylongwordthatdoesnotfitintoasinglelineofthebox and more",
        b"one\ntwo\n\nfour",
        b"line of exactly thirty-two chars line of exactly thirty-two chars",
        b"\\\\not a script",
        b"\\",
        b"\\ak.say(\"hi\\x41\\u{1F}\\n\"); // done",
        b"\\let a=0x1F+0b10+017+1.5e-3; for(;;) f [a] (b) /* c * / d */",
        b"\\`a${b}c$d\\u0041` 'q\\'' \"open\nif(x) while (y) foo\n (z)",
        b"\\function akPrint(ak){return typeof NaN}#@ undefined1 Uint8Array.x .5.6",
    ];
    let spots = [[30, 12], [3, 20], [44, -3], [20, 33], [-30, 9]];
    compare("talk_box", |name, cells| {
        let (text, spot) = name.split_once('_').unwrap();
        let spot: usize = spot.parse().unwrap();
        if text == "lines" {
            let lines: String = (0..spot).map(|i| format!("line {i}\n")).collect();
            TalkBox::new(lines.as_bytes()).paint(cells, 22, 10, false, Some(b"speaker"));
            return;
        }
        let mut talk = TalkBox::default();
        for &c in texts[text.parse::<usize>().unwrap()] {
            talk.input(c);
        }
        (0..spot * 3).for_each(|_| talk.move_cursor(Cursor::Left));
        let speaker: Option<&[u8]> = match spot {
            1 => Some(b"somebody"),
            3 => Some(b"a name that is longer than the text of the box"),
            _ => None,
        };
        let [x, y] = spots[spot];
        talk.paint(cells, x, y, spot % 2 == 0, speaker);
    });
}

#[test]
fn the_keyboard_looks_like_in_cpp() {
    let painter = KeyboardPainter::default();
    compare("keyboard", |name, cells| {
        let (plane, direction) = name.split_once('_').unwrap();
        let plane = plane.parse().unwrap();
        let mut look = KeyboardLook {
            plane,
            hidden: plane as i32 * 6,
            ..Default::default()
        };
        look.lit[1][9] = true;
        look.lit[2][0] = true;
        if plane == 0 {
            look.lit[0][1] = true;
        } else {
            look.lit[0][5] = true;
            let (row, column) = match direction.parse().unwrap() {
                0 => (1, 1),
                1 => (0, 2),
                2 => (0, 3),
                3 => (1, 2),
                4 => (2, 3),
                5 => (2, 2),
                6 => (2, 1),
                7 => (2, 0),
                8 => (1, 0),
                9 => (0, 0),
                _ => (0, 1),
            };
            look.pad = Some((plane, Some((row, column + 3 * plane))));
        }
        painter.paint(cells, &look);
    });
}

#[test]
fn keys_are_where_they_are_in_cpp() {
    let painter = KeyboardPainter::default();
    compare("keyboard_keys", |name, cells| {
        let (plane, height) = name.split_once('_').unwrap();
        let columns = cells.width();
        assert_eq!(KeyboardPainter::height(columns).to_string(), height);
        let mut keyboard = OnScreenKeyboard::default();
        keyboard.plane = plane.parse().unwrap();
        for y in 0..cells.height() {
            for x in 0..columns {
                if let Some((row, column)) = painter.key_at(columns, [x, y]) {
                    let gl = match keyboard.cap(row, column) {
                        Cap::LeftShift => 1,
                        Cap::RightShift => 2,
                        Cap::Char(c) => c,
                    };
                    let cell = cells.cell_mut(x, y).unwrap();
                    (cell.fg, cell.bk, cell.gl, cell.spare) = (0, 0, gl, 1);
                }
            }
        }
    });
}
