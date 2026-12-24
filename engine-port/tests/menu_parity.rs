//! Compares the menus, the talk box, the on-screen keyboard and the gamepad screen with
//! the C++ "Classic CP437" runtime. `scripts/cp437_reference/record_menu.cpp` made the
//! recordings.

#[path = "common/ui_recording.rs"]
mod ui_recording;

use std::io::Read;
use std::time::Duration;

use asciicker_engine::input::keyboard::Cap;
use asciicker_engine::input::mapping::Mapping;
use asciicker_engine::input::{Cursor, OnScreenKeyboard, Phase, ScreenInput, ScreenKey};
use asciicker_engine::ui::Font1;
use asciicker_engine::ui::background::Background;
use asciicker_engine::ui::gamepad_map::{self, GamepadScreen, Grip, Typing};
use asciicker_engine::ui::keyboard::{KeyboardLook, KeyboardPainter};
use asciicker_engine::ui::menu::navigation::{Menu, Reaction, Style};
use asciicker_engine::ui::menu::screen::{Logo, paint_loading};
use asciicker_engine::ui::menu::tree::{Command, Item, ItemKind};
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
        talk.paint(cells, x, y, spot.is_multiple_of(2), speaker);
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

#[test]
fn the_gamepad_screen_looks_like_in_cpp() {
    let mut screen = GamepadScreen::default();
    let mut now = Duration::ZERO;
    let mut set_ps5 = |screen: &mut GamepadScreen, mapping: &mut Mapping, is_ps5| {
        if screen.is_ps5() != is_ps5 {
            // An earlier change has to be over before the next one.
            now += Duration::from_secs(1);
            let mut cells = ui_recording::pattern_cells(45, 36);
            screen.paint(&mut cells, mapping, now, 0);
            screen.input(mapping, ScreenInput::Char(b'z'));
            now += Duration::from_secs(1);
        }
        now
    };
    compare("gamepad", |name, cells| {
        let mut words = name.split('_');
        let mut number = || words.next().unwrap().parse::<i32>().ok();
        let Some(axes) = number() else {
            let mut mapping = connected_pad(6, 15);
            let now = set_ps5(&mut screen, &mut mapping, false);
            screen.open();
            screen.follow(&mapping);
            press(&mut mapping, 3);
            let mut before = ui_recording::pattern_cells(106, 76);
            screen.paint(&mut before, &mapping, now, 0);
            screen.input(&mut mapping, ScreenInput::Char(b'z'));
            let steps = number().unwrap() as u64;
            let later = Duration::from_micros(steps * 16384 + 100);
            screen.paint(cells, &mapping, now + later, 0);
            return;
        };
        let buttons = number().unwrap();
        let variant = number().unwrap();
        let mut mapping = connected_pad(axes as usize, buttons as usize);
        let now = set_ps5(&mut screen, &mut mapping, variant == 3);
        screen.open();
        screen.follow(&mapping);
        match variant {
            1 => press(&mut mapping, 1),
            2 if axes > 4 => {
                // Leaves the focus on the positive half of the second axis.
                for value in [20000, 0] {
                    mapping.set_axis(1, value);
                    screen.follow(&mapping);
                }
                let mut bytes = mapping.bytes().to_vec();
                bytes[..7].copy_from_slice(&[0xFE, 0xFE, 0xFC, 0xFC, 4, 4, 0xFF]);
                mapping.set_bytes(&bytes);
            }
            3 => press(&mut mapping, 5),
            _ => {}
        }
        if variant == 4 {
            screen.paint(&mut cells.clone(), &mapping, now, 0);
            let [width, height] = [cells.width(), cells.height()];
            // The button A of the picture.
            let [x, y] = gamepad_map::origin([width, height], &mapping);
            for (phase, cell) in [
                (Phase::Begin, [x + 37, y - 17]),
                (Phase::Move, [width / 2, height / 2]),
            ] {
                let id = 0;
                screen.input(&mut mapping, ScreenInput::Pointer { id, phase, cell });
            }
            assert_eq!(screen.grip(), Some(Grip::Output(0x80)));
        }
        screen.paint(cells, &mapping, now, 0);
    });
}

#[test]
fn the_gamepad_screen_reacts_like_in_cpp() {
    let mut screen = GamepadScreen::default();
    let mut mapping = Mapping::default();
    let mut now = Duration::ZERO;
    follow("gamepad", |words| {
        let mut is_closed = false;
        let number = |i: usize| words[i].parse::<i32>().unwrap();
        match words[0] {
            "connect" => {
                mapping = connected_pad(number(1) as usize, number(2) as usize);
                screen.open();
                screen.follow(&mapping);
                if screen.is_ps5() {
                    screen.input(&mut mapping, ScreenInput::Char(b'z'));
                }
            }
            "key" => {
                let input = match number(1) {
                    0 => ScreenInput::Char(b' '),
                    1 => ScreenInput::Key(ScreenKey::Enter),
                    3 => ScreenInput::Key(ScreenKey::Up),
                    4 => ScreenInput::Key(ScreenKey::Down),
                    5 => ScreenInput::Key(ScreenKey::Left),
                    6 => ScreenInput::Key(ScreenKey::Right),
                    c => ScreenInput::Char(c as u8),
                };
                is_closed = screen.input(&mut mapping, input);
            }
            "contact" => {
                let pointer = ScreenInput::Pointer {
                    id: 0,
                    phase: PHASES[number(1) as usize],
                    cell: [number(2), number(3)],
                };
                is_closed = screen.input(&mut mapping, pointer);
            }
            _ => {
                let (input, value) = (number(1) as usize, number(2) as i16);
                match input.checked_sub(mapping.axes()) {
                    None => mapping.set_axis(input, value),
                    Some(button) => mapping.set_button(button, value),
                };
                screen.follow(&mapping);
            }
        }
        // The change to the other pad is over.
        now += Duration::from_secs(1);
        screen.paint(&mut ui_recording::pattern_cells(106, 90), &mapping, now, 0);
        let typing = match screen.typing() {
            None => 255,
            Some(Typing::First) => 0,
            Some(Typing::Second(_)) => 1,
        };
        let contact = match screen.grip() {
            None => String::from("-1 -"),
            Some(Grip::Word(word)) => format!("0 255,{word}"),
            Some(Grip::Output(output)) => format!("0 {output},255"),
            Some(Grip::Nothing) => String::from("0 255,255"),
        };
        Some(format!(
            "{} {} {typing} {} {contact} {}",
            hex(mapping.bytes()),
            screen.focus(),
            screen.is_ps5() as u8,
            if is_closed { "closed" } else { "open" },
        ))
    });
}

const PHASES: [Phase; 4] = [Phase::Begin, Phase::Move, Phase::End, Phase::Cancel];

/// As `connect` of the recorder.
fn connected_pad(axes: usize, buttons: usize) -> Mapping {
    let mut bytes = Vec::new();
    for axis in 0..axes as u8 {
        bytes.extend(match axis {
            0..4 => [axis | 0x40, axis],
            4..6 => [0xFF, axis],
            _ => [0xFF; 2],
        });
    }
    let output = |button| if button < 15 { button | 0x80 } else { 0xFF };
    bytes.extend((0..buttons as u8).map(output));
    Mapping::new(axes, buttons, bytes)
}

/// As `press` of the recorder.
fn press(mapping: &mut Mapping, seed: i32) {
    for axis in 0..mapping.axes() {
        let value = (seed * 7919 + axis as i32 * 15013) % 65535 - 32767;
        mapping.set_axis(axis, value as i16);
    }
    for button in 0..mapping.buttons() {
        mapping.set_button(
            button,
            ((seed * 3571 + button as i32 * 9973) % 32768) as i16,
        );
    }
}

/// What the switches of the C++ menus change.
#[derive(Default)]
struct Switches {
    fullscreen: bool,
    perspective: bool,
    blood: bool,
    mute: bool,
    mobile_controls: bool,
}

impl Switches {
    fn obey(&mut self, command: Command) {
        match command {
            Command::Fullscreen => self.fullscreen = !self.fullscreen,
            Command::Perspective => self.perspective = !self.perspective,
            Command::Blood => self.blood = !self.blood,
            Command::Mute => self.mute = !self.mute,
            _ => {}
        }
    }

    fn state(&self) -> String {
        let Self {
            fullscreen,
            perspective,
            blood,
            mute,
            ..
        } = *self;
        let digits = [fullscreen, perspective, blood, mute].map(|on| if on { '1' } else { '0' });
        digits.iter().collect()
    }

    fn video(&self) -> Item {
        menu(
            "VIDEO",
            vec![
                action("ZOOM IN", Command::ZoomIn),
                action("ZOOM OUT", Command::ZoomOut),
                switch("FULL SCREEN", self.fullscreen, Command::Fullscreen),
                switch("PERSPECTIVE", self.perspective, Command::Perspective),
                switch("SHOW BLOOD", self.blood, Command::Blood),
            ],
        )
    }

    /// The main menu of C++. Its entries that do nothing or are not in the port have
    /// some other command here.
    fn main_menu(&self, has_game: bool) -> Vec<Item> {
        let mut items = vec![
            action("NEW GAME", Command::NewGame),
            self.video(),
            menu(
                "CONTROLS",
                vec![
                    action("KEYBOARD", Command::NewGame),
                    action("MOUSE", Command::NewGame),
                    action("TOUCH", Command::NewGame),
                    action("GAMEPAD", Command::GamepadScreen),
                ],
            ),
            menu(
                "TOOLS",
                vec![
                    action("XP SPRITE EDITOR", Command::NewGame),
                    action("ASSET GENERATOR", Command::NewGame),
                ],
            ),
            switch("MUTE SOUND", self.mute, Command::Mute),
            exit(),
        ];
        if has_game {
            items.insert(0, action("CONTINUE", Command::Continue));
        }
        items
    }

    fn game_menu(&self) -> Vec<Item> {
        let mut video = self.video();
        if let ItemKind::Menu(items) = &mut video.kind {
            items.push(switch("FIRST PERSON", false, Command::NewGame));
        }
        let mobile = switch("MOBILE CONTROLS", self.mobile_controls, Command::NewGame);
        vec![
            video,
            switch("MUTE SOUND", self.mute, Command::Mute),
            menu(
                "CONTROLS",
                vec![
                    action("KEYBOARD", Command::NewGame),
                    action("MOUSE", Command::NewGame),
                    menu("TOUCH", vec![mobile]),
                    action("GAMEPAD", Command::GamepadScreen),
                ],
            ),
            action("MAIN MENU", Command::MainMenu),
            exit(),
        ]
    }
}

fn item(label: &str, kind: ItemKind) -> Item {
    Item {
        label: label.into(),
        kind,
    }
}

fn menu(label: &str, items: Vec<Item>) -> Item {
    item(label, ItemKind::Menu(items))
}

fn action(label: &str, command: Command) -> Item {
    item(label, ItemKind::Action(command))
}

fn switch(label: &str, is_on: bool, command: Command) -> Item {
    item(label, ItemKind::Switch(is_on, command))
}

fn exit() -> Item {
    menu(
        "EXIT?",
        vec![action("NO", Command::Back), action("YES", Command::Exit)],
    )
}

/// Go to the level with these selections, by touch where nothing is selected.
fn choose(style: Style, items: &[Item], selections: &[i32]) -> Menu {
    let mut menu = Menu::new(style, true);
    let mut key = |key| menu.input(items, [45, 200], ScreenInput::Key(key));
    for (depth, &selection) in selections.iter().enumerate() {
        if depth > 0 {
            key(ScreenKey::Enter);
        }
        for _ in 0..selection {
            key(ScreenKey::Down);
        }
    }
    if selections.last() == Some(&-1) {
        let cancel = ScreenInput::Pointer {
            id: 1,
            phase: Phase::Cancel,
            cell: [0, 0],
        };
        menu.input(items, [45, 200], cancel);
    }
    menu
}

const MAIN_MENUS: [&[i32]; 5] = [&[1], &[2, 2], &[3, -1], &[4, 0], &[6, 1]];
const GAME_MENUS: [&[i32]; 5] = [&[0], &[0, 3], &[2, -1], &[2, 2, 0], &[4, 1]];

#[test]
fn the_main_menu_looks_like_in_cpp() {
    let font = Font1::default();
    compare("main_menu", |name, cells| {
        let numbers: Vec<i32> = name.split('_').map(|n| n.parse().unwrap()).collect();
        let &[number, scroll, dither] = &numbers[..] else {
            panic!("{name}");
        };
        let switches = Switches {
            fullscreen: number % 2 == 1,
            perspective: scroll == 0,
            mute: scroll != 0,
            ..Default::default()
        };
        let items = switches.main_menu(true);
        let mut menu = choose(Style::Main, &items, MAIN_MENUS[number as usize]);
        menu.jump(scroll);
        menu.paint(cells, &font, &items, dither);
    });
}

#[test]
fn the_screen_of_the_main_menu_looks_like_in_cpp() {
    let (font, logo) = (Font1::default(), Logo::default());
    let mut background = Background::default();
    compare("main_menu_screen", |name, cells| {
        background.paint(cells);
        if let Some(done) = name.strip_prefix("loading_") {
            logo.paint(cells);
            paint_loading(cells, &font, done.parse::<f32>().unwrap() / 100.0);
        } else {
            let items = Switches::default().main_menu(false);
            Menu::new(Style::Main, true).paint(cells, &font, &items, 0);
            logo.paint(cells);
        }
    });
}

#[test]
fn the_menu_in_the_game_looks_like_in_cpp() {
    let font = Font1::default();
    compare("game_menu", |name, cells| {
        let number: usize = name.parse().unwrap();
        let switches = Switches {
            fullscreen: number % 2 == 1,
            perspective: cells.width() > 100,
            mobile_controls: cells.width() > 100,
            ..Default::default()
        };
        let items = switches.game_menu();
        choose(Style::Game, &items, GAME_MENUS[number]).paint(cells, &font, &items, 0);
    });
}

fn menu_input(words: &[&str]) -> ScreenInput {
    let number = |i: usize| words[i].parse::<i32>().unwrap();
    match words[0] {
        "key" => ScreenInput::Key(match words[1] {
            "up" => ScreenKey::Up,
            "down" => ScreenKey::Down,
            "left" => ScreenKey::Left,
            "right" => ScreenKey::Right,
            "enter" => ScreenKey::Enter,
            "escape" => ScreenKey::Escape,
            _ => ScreenKey::Backspace,
        }),
        "pad" => ScreenInput::PadButton {
            button: number(1) as usize,
            down: number(2) == 1,
        },
        "wheel" => ScreenInput::Wheel(if number(1) == 1 { 1 } else { -1 }),
        device => ScreenInput::Pointer {
            id: (device == "touch") as usize,
            phase: PHASES[number(1) as usize],
            cell: [number(2), number(3)],
        },
    }
}

fn selections(menu: &Menu) -> String {
    let selected = menu.selected().iter();
    let texts = selected.map(|&i| i.map_or("-1".into(), |i| i.to_string()));
    let texts: Vec<String> = texts.collect();
    format!("{} {}", texts.len() - 1, texts.join(" "))
}

#[test]
fn the_main_menu_reacts_like_in_cpp() {
    let font = Font1::default();
    let mut switches = Switches::default();
    let mut menu = Menu::new(Style::Main, true);
    follow("main_menu", |words| {
        let reaction = menu.input(&switches.main_menu(true), [45, 36], menu_input(words));
        let mut dissolves = reaction == Some(Reaction::Changed);
        if let Some(Reaction::Do(command)) = reaction {
            switches.obey(command);
            dissolves = matches!(
                command,
                Command::ZoomIn | Command::ZoomOut | Command::Fullscreen | Command::GamepadScreen
            );
            if command == Command::Continue {
                // Mouse and fingers leave nothing selected.
                menu = Menu::new(Style::Main, matches!(words[0], "key" | "pad"));
            }
        }
        let mut cells = ui_recording::pattern_cells(45, 36);
        menu.paint(&mut cells, &font, &switches.main_menu(true), 0);
        let [scroll, shown] = menu.scroll();
        Some(format!(
            "{} | {scroll} {shown} {} {}",
            selections(&menu),
            switches.state(),
            dissolves as u8
        ))
    });
}

#[test]
fn the_menu_in_the_game_reacts_like_in_cpp() {
    let mut switches = Switches::default();
    let mut menu = Menu::new(Style::Game, true);
    follow("game_menu", |words| {
        if words[0] == "open" {
            menu = Menu::new(Style::Game, words[1] == "0");
            return Some(format!("{} | -", selections(&menu)));
        }
        let reaction = menu.input(&switches.game_menu(), [60, 60], menu_input(words));
        let mut state = selections(&menu);
        let (mut main_menu, mut gamepad) = (0, 0);
        if reaction == Some(Reaction::Close) {
            state = "-1".into();
        }
        if let Some(Reaction::Do(command)) = reaction {
            switches.obey(command);
            main_menu = (command == Command::MainMenu) as u8;
            gamepad = (command == Command::GamepadScreen) as u8;
            if main_menu + gamepad > 0 {
                state = "-1".into();
            }
        }
        Some(format!(
            "{state} | {}{main_menu}{gamepad}",
            switches.state()
        ))
    });
}
