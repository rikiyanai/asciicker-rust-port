//! Turns the events of a terminal into the messages that Bevy sends for a window.

use std::time::{Duration, Instant};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input::mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::prelude::{Entity, Vec2};
use bevy::window::CursorMoved;
use crossterm::event as term;
use crossterm::event::KeyModifiers;

/// Most terminals do not tell when a key is released. Without a repeat for this long it
/// counts as released. The runtime waits 50 ms, but macOS and the Linux console repeat
/// keys only every 90 ms, and walking would stutter.
const HOLD: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq)]
pub enum TerminalInput {
    Key(KeyboardInput),
    Button(MouseButtonInput),
    Moved(CursorMoved),
    Wheel(MouseWheel),
    Resized([u16; 2]),
    Quit,
}

struct HeldKey {
    code: KeyCode,
    logical: Key,
    last_press: Instant,
}

pub struct Translator {
    window: Entity,
    /// Whether the terminal reports releases.
    has_releases: bool,
    held: Vec<HeldKey>,
    modifiers: KeyModifiers,
    cursor: Option<Vec2>,
}

impl Translator {
    pub fn new(window: Entity, has_releases: bool) -> Self {
        Self {
            window,
            has_releases,
            held: Vec::new(),
            modifiers: KeyModifiers::empty(),
            cursor: None,
        }
    }

    pub fn translate(&mut self, event: &term::Event, now: Instant, out: &mut Vec<TerminalInput>) {
        match event {
            term::Event::Key(key) => self.key(key, now, out),
            term::Event::Mouse(mouse) => self.mouse(mouse, out),
            &term::Event::Resize(columns, rows) => {
                out.push(TerminalInput::Resized([columns, rows]))
            }
            term::Event::FocusLost => self.release_all(out),
            term::Event::FocusGained | term::Event::Paste(_) => {}
        }
    }

    /// Release the keys that the terminal no longer repeats.
    pub fn expire(&mut self, now: Instant, out: &mut Vec<TerminalInput>) {
        let is_expired = |key: &HeldKey| now.duration_since(key.last_press) >= HOLD;
        if !self.has_releases && self.held.iter().all(is_expired) {
            self.release_all(out);
        }
    }

    fn release_all(&mut self, out: &mut Vec<TerminalInput>) {
        for key in std::mem::take(&mut self.held) {
            out.push(self.key_message(key.code, key.logical, ButtonState::Released));
        }
        self.set_modifiers(KeyModifiers::empty(), out);
    }

    fn key(&mut self, key: &term::KeyEvent, now: Instant, out: &mut Vec<TerminalInput>) {
        let is_pressed = key.kind != term::KeyEventKind::Release;
        let quits = match key.code {
            term::KeyCode::Char('c' | 'C') => key.modifiers.contains(KeyModifiers::CONTROL),
            term::KeyCode::Char('u' | 'U') => key.modifiers.contains(KeyModifiers::ALT),
            _ => false,
        };
        if quits && is_pressed {
            out.push(TerminalInput::Quit);
            return;
        }
        if let term::KeyCode::Modifier(modifier) = key.code {
            // Some terminals count the key itself among the modifiers and some do not.
            let mut modifiers = key.modifiers;
            modifiers.set(modifier_flag(modifier), is_pressed);
            self.set_modifiers(modifiers, out);
            return;
        }
        let Some((code, logical)) = key_names(key) else {
            return;
        };
        self.set_modifiers(key.modifiers, out);

        let held = self.held.iter().position(|held| held.code == code);
        if !is_pressed {
            if let Some(index) = held {
                self.held.remove(index);
                out.push(self.key_message(code, logical, ButtonState::Released));
            }
            return;
        }
        if let Some(index) = held {
            self.held[index].last_press = now;
        } else {
            if !self.has_releases {
                // Terminals repeat only the last key.
                for other in std::mem::take(&mut self.held) {
                    out.push(self.key_message(other.code, other.logical, ButtonState::Released));
                }
            }
            self.held.push(HeldKey {
                code,
                logical: logical.clone(),
                last_press: now,
            });
        }
        let mut message = self.key_message(code, logical, ButtonState::Pressed);
        if let TerminalInput::Key(input) = &mut message {
            input.repeat = held.is_some();
        }
        out.push(message);
    }

    fn key_message(
        &self,
        key_code: KeyCode,
        logical_key: Key,
        state: ButtonState,
    ) -> TerminalInput {
        let types = state == ButtonState::Pressed
            && !self
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
        let text = match &logical_key {
            Key::Character(text) if types => Some(text.clone()),
            Key::Space if types => Some(" ".into()),
            Key::Enter if types => Some("\r".into()),
            Key::Tab if types => Some("\t".into()),
            Key::Backspace if types => Some("\u{8}".into()),
            Key::Escape if types => Some("\u{1b}".into()),
            _ => None,
        };
        TerminalInput::Key(KeyboardInput {
            key_code,
            logical_key,
            state,
            text,
            repeat: false,
            window: self.window,
        })
    }

    fn set_modifiers(&mut self, modifiers: KeyModifiers, out: &mut Vec<TerminalInput>) {
        let keys = [
            (KeyModifiers::SHIFT, KeyCode::ShiftLeft, Key::Shift),
            (KeyModifiers::CONTROL, KeyCode::ControlLeft, Key::Control),
            (KeyModifiers::ALT, KeyCode::AltLeft, Key::Alt),
            (KeyModifiers::SUPER, KeyCode::SuperLeft, Key::Super),
        ];
        let changed = self.modifiers ^ modifiers;
        self.modifiers = modifiers;
        for (flag, code, logical) in keys {
            if changed.contains(flag) {
                let state = if modifiers.contains(flag) {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                out.push(self.key_message(code, logical, state));
            }
        }
    }

    fn mouse(&mut self, mouse: &term::MouseEvent, out: &mut Vec<TerminalInput>) {
        // The centre of the cell, whose size is one pixel.
        let position = Vec2::new(mouse.column as f32 + 0.5, mouse.row as f32 + 0.5);
        if self.cursor != Some(position) {
            out.push(TerminalInput::Moved(CursorMoved {
                window: self.window,
                position,
                delta: self.cursor.map(|cursor| position - cursor),
            }));
            self.cursor = Some(position);
        }
        let button = |button, state| {
            TerminalInput::Button(MouseButtonInput {
                button: match button {
                    term::MouseButton::Left => MouseButton::Left,
                    term::MouseButton::Right => MouseButton::Right,
                    term::MouseButton::Middle => MouseButton::Middle,
                },
                state,
                window: self.window,
            })
        };
        let wheel = |x, y| {
            TerminalInput::Wheel(MouseWheel {
                unit: MouseScrollUnit::Line,
                x,
                y,
                window: self.window,
            })
        };
        out.push(match mouse.kind {
            term::MouseEventKind::Down(which) => button(which, ButtonState::Pressed),
            term::MouseEventKind::Up(which) => button(which, ButtonState::Released),
            term::MouseEventKind::ScrollUp => wheel(0.0, 1.0),
            term::MouseEventKind::ScrollDown => wheel(0.0, -1.0),
            term::MouseEventKind::ScrollLeft => wheel(-1.0, 0.0),
            term::MouseEventKind::ScrollRight => wheel(1.0, 0.0),
            term::MouseEventKind::Drag(_) | term::MouseEventKind::Moved => return,
        });
    }
}

fn modifier_flag(key: term::ModifierKeyCode) -> KeyModifiers {
    use term::ModifierKeyCode::*;
    match key {
        LeftShift | RightShift => KeyModifiers::SHIFT,
        LeftControl | RightControl => KeyModifiers::CONTROL,
        LeftAlt | RightAlt => KeyModifiers::ALT,
        LeftSuper | RightSuper => KeyModifiers::SUPER,
        _ => KeyModifiers::empty(),
    }
}

/// The names that Bevy has for a key. Terminals send characters, so the place on the
/// keyboard is that of a US keyboard.
fn key_names(key: &term::KeyEvent) -> Option<(KeyCode, Key)> {
    let is_keypad = key.state.contains(term::KeyEventState::KEYPAD);
    let names = match key.code {
        term::KeyCode::Char(' ') => (KeyCode::Space, Key::Space),
        term::KeyCode::Char(char) => {
            let code = if is_keypad {
                keypad_code(char)?
            } else {
                character_code(char)
            };
            (code, Key::Character(char.to_string().into()))
        }
        term::KeyCode::Enter if is_keypad => (KeyCode::NumpadEnter, Key::Enter),
        term::KeyCode::Enter => (KeyCode::Enter, Key::Enter),
        term::KeyCode::Tab | term::KeyCode::BackTab => (KeyCode::Tab, Key::Tab),
        term::KeyCode::Backspace => (KeyCode::Backspace, Key::Backspace),
        term::KeyCode::Esc => (KeyCode::Escape, Key::Escape),
        term::KeyCode::Left => (KeyCode::ArrowLeft, Key::ArrowLeft),
        term::KeyCode::Right => (KeyCode::ArrowRight, Key::ArrowRight),
        term::KeyCode::Up => (KeyCode::ArrowUp, Key::ArrowUp),
        term::KeyCode::Down => (KeyCode::ArrowDown, Key::ArrowDown),
        term::KeyCode::Home => (KeyCode::Home, Key::Home),
        term::KeyCode::End => (KeyCode::End, Key::End),
        term::KeyCode::PageUp => (KeyCode::PageUp, Key::PageUp),
        term::KeyCode::PageDown => (KeyCode::PageDown, Key::PageDown),
        term::KeyCode::Insert => (KeyCode::Insert, Key::Insert),
        term::KeyCode::Delete => (KeyCode::Delete, Key::Delete),
        term::KeyCode::F(1) => (KeyCode::F1, Key::F1),
        term::KeyCode::F(2) => (KeyCode::F2, Key::F2),
        term::KeyCode::F(3) => (KeyCode::F3, Key::F3),
        term::KeyCode::F(4) => (KeyCode::F4, Key::F4),
        term::KeyCode::F(5) => (KeyCode::F5, Key::F5),
        term::KeyCode::F(6) => (KeyCode::F6, Key::F6),
        term::KeyCode::F(7) => (KeyCode::F7, Key::F7),
        term::KeyCode::F(8) => (KeyCode::F8, Key::F8),
        term::KeyCode::F(9) => (KeyCode::F9, Key::F9),
        term::KeyCode::F(10) => (KeyCode::F10, Key::F10),
        term::KeyCode::F(11) => (KeyCode::F11, Key::F11),
        term::KeyCode::F(12) => (KeyCode::F12, Key::F12),
        _ => return None,
    };
    Some(names)
}

fn character_code(char: char) -> KeyCode {
    use KeyCode::*;
    match char.to_ascii_lowercase() {
        'a' => KeyA,
        'b' => KeyB,
        'c' => KeyC,
        'd' => KeyD,
        'e' => KeyE,
        'f' => KeyF,
        'g' => KeyG,
        'h' => KeyH,
        'i' => KeyI,
        'j' => KeyJ,
        'k' => KeyK,
        'l' => KeyL,
        'm' => KeyM,
        'n' => KeyN,
        'o' => KeyO,
        'p' => KeyP,
        'q' => KeyQ,
        'r' => KeyR,
        's' => KeyS,
        't' => KeyT,
        'u' => KeyU,
        'v' => KeyV,
        'w' => KeyW,
        'x' => KeyX,
        'y' => KeyY,
        'z' => KeyZ,
        '1' | '!' => Digit1,
        '2' | '@' => Digit2,
        '3' | '#' => Digit3,
        '4' | '$' => Digit4,
        '5' | '%' => Digit5,
        '6' | '^' => Digit6,
        '7' | '&' => Digit7,
        '8' | '*' => Digit8,
        '9' | '(' => Digit9,
        '0' | ')' => Digit0,
        '-' | '_' => Minus,
        '=' | '+' => Equal,
        '[' | '{' => BracketLeft,
        ']' | '}' => BracketRight,
        '\\' | '|' => Backslash,
        ';' | ':' => Semicolon,
        '\'' | '"' => Quote,
        ',' | '<' => Comma,
        '.' | '>' => Period,
        '/' | '?' => Slash,
        '`' | '~' => Backquote,
        _ => Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
    }
}

fn keypad_code(char: char) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match char {
        '0' => Numpad0,
        '1' => Numpad1,
        '2' => Numpad2,
        '3' => Numpad3,
        '4' => Numpad4,
        '5' => Numpad5,
        '6' => Numpad6,
        '7' => Numpad7,
        '8' => Numpad8,
        '9' => Numpad9,
        '+' => NumpadAdd,
        '-' => NumpadSubtract,
        '*' => NumpadMultiply,
        '/' => NumpadDivide,
        '.' => NumpadDecimal,
        ',' => NumpadComma,
        '=' => NumpadEqual,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyEventKind, MouseEvent, MouseEventKind};

    struct Terminal {
        translator: Translator,
        start: Instant,
    }

    impl Terminal {
        fn new(has_releases: bool) -> Self {
            Self {
                translator: Translator::new(Entity::PLACEHOLDER, has_releases),
                start: Instant::now(),
            }
        }

        /// The changes of keys after an event at a time in milliseconds.
        fn send(&mut self, ms: u64, event: Option<KeyEvent>) -> Vec<(KeyCode, bool, bool)> {
            let now = self.start + Duration::from_millis(ms);
            let mut out = Vec::new();
            if let Some(event) = event {
                let event = term::Event::Key(event);
                self.translator.translate(&event, now, &mut out);
            }
            self.translator.expire(now, &mut out);
            let keys = out.into_iter().map(|input| match input {
                TerminalInput::Key(key) => (key.key_code, key.state.is_pressed(), key.repeat),
                other => panic!("{other:?}"),
            });
            keys.collect()
        }
    }

    fn press(char: char, modifiers: KeyModifiers) -> Option<KeyEvent> {
        Some(KeyEvent::new(term::KeyCode::Char(char), modifiers))
    }

    #[test]
    fn keys_are_released_when_the_terminal_stops_repeating_them() {
        use KeyCode::*;
        let mut terminal = Terminal::new(false);
        let none = KeyModifiers::empty();
        assert_eq!(terminal.send(0, press('w', none)), [(KeyW, true, false)]);
        assert_eq!(terminal.send(90, press('w', none)), [(KeyW, true, true)]);
        assert_eq!(terminal.send(180, None), []);
        assert_eq!(terminal.send(190, None), [(KeyW, false, false)]);
        assert_eq!(terminal.send(500, None), []);
    }

    #[test]
    fn a_new_key_replaces_the_one_before_and_brings_its_modifiers() {
        use KeyCode::*;
        let mut terminal = Terminal::new(false);
        terminal.send(0, press('w', KeyModifiers::empty()));
        assert_eq!(
            terminal.send(10, press('A', KeyModifiers::SHIFT)),
            [
                (ShiftLeft, true, false),
                (KeyW, false, false),
                (KeyA, true, false)
            ]
        );
        assert_eq!(
            terminal.send(110, None),
            [(KeyA, false, false), (ShiftLeft, false, false)]
        );
    }

    #[test]
    fn terminals_that_report_releases_can_hold_several_keys() {
        use KeyCode::*;
        let mut terminal = Terminal::new(true);
        let none = KeyModifiers::empty();
        terminal.send(0, press('w', none));
        assert_eq!(terminal.send(10, press('d', none)), [(KeyD, true, false)]);
        assert_eq!(terminal.send(5000, None), []);
        let release = KeyEvent {
            kind: KeyEventKind::Release,
            ..press('w', none).unwrap()
        };
        assert_eq!(terminal.send(5001, Some(release)), [(KeyW, false, false)]);
        assert_eq!(terminal.send(5002, Some(release)), []);
    }

    #[test]
    fn text_comes_without_control_and_alt() {
        let mut translator = Translator::new(Entity::PLACEHOLDER, false);
        let mut text_of = |char, modifiers| {
            let event = term::Event::Key(press(char, modifiers).unwrap());
            let mut out = Vec::new();
            translator.translate(&event, Instant::now(), &mut out);
            match out.pop() {
                Some(TerminalInput::Key(key)) => key.text.map(|text| text.to_string()),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(text_of('?', KeyModifiers::SHIFT), Some("?".into()));
        assert_eq!(text_of('é', KeyModifiers::empty()), Some("é".into()));
        assert_eq!(text_of('x', KeyModifiers::CONTROL), None);
    }

    #[test]
    fn control_c_and_alt_u_quit() {
        for (char, modifiers) in [('c', KeyModifiers::CONTROL), ('u', KeyModifiers::ALT)] {
            let mut out = Vec::new();
            let event = term::Event::Key(press(char, modifiers).unwrap());
            Translator::new(Entity::PLACEHOLDER, false).translate(&event, Instant::now(), &mut out);
            assert_eq!(out, [TerminalInput::Quit]);
        }
    }

    #[test]
    fn clicks_come_after_the_move_to_their_cell() {
        let mut translator = Translator::new(Entity::PLACEHOLDER, false);
        let mut out = Vec::new();
        let click = term::Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(term::MouseButton::Left),
            column: 7,
            row: 3,
            modifiers: KeyModifiers::empty(),
        });
        translator.translate(&click, Instant::now(), &mut out);
        assert!(
            matches!(&out[0], TerminalInput::Moved(moved) if moved.position == Vec2::new(7.5, 3.5))
        );
        assert!(matches!(&out[1], TerminalInput::Button(button) if button.state.is_pressed()));
        assert_eq!(out.len(), 2);
    }
}
