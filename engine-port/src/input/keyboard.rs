//! The keyboard on the screen: its keys, what they type and which of them are lit.

use std::collections::HashSet;

use bevy::prelude::{KeyCode, Resource};

use super::mapping::PadOutput;

/// Rows from top to bottom. `L` and `R` stand for the shift keys, `\n` is Enter.
const PLANES: [[&[u8; 10]; 3]; 3] = [
    [b"qwertyuiop", b"asdfghjkl\n", b"Lzxcvbnm R"],
    [b"0123456789", b",.?+-*/_=\n", b"L\\:;'\"`| R"],
    [b"0123456789", b"(){}[]<>~\n", b"L!@#$%^& R"],
];

const LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// A key of the on-screen keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cap {
    LeftShift,
    RightShift,
    Char(u8),
}

impl Cap {
    /// What the key types. Shift makes capitals and turns Space into Backspace.
    pub fn typed(self, shift: bool) -> Option<u8> {
        match self {
            Cap::Char(b' ') if shift => Some(8),
            Cap::Char(char) if shift => Some(char.to_ascii_uppercase()),
            Cap::Char(char) => Some(char),
            Cap::LeftShift | Cap::RightShift => None,
        }
    }

    /// The real key that lights this one. Signs have none.
    fn key(self) -> Option<KeyCode> {
        match self {
            Cap::LeftShift => Some(KeyCode::ShiftLeft),
            Cap::RightShift => Some(KeyCode::ShiftRight),
            Cap::Char(b' ') => Some(KeyCode::Space),
            Cap::Char(b'\n') => Some(KeyCode::Enter),
            Cap::Char(char @ b'a'..=b'z') => Some(LETTERS[(char - b'a') as usize]),
            Cap::Char(char @ b'0'..=b'9') => Some(DIGITS[(char - b'0') as usize]),
            Cap::Char(_) => None,
        }
    }
}

/// State of the on-screen keyboard. Whether it is shown is in `UiState::keyboard`.
#[derive(Resource, Clone, Debug)]
pub struct OnScreenKeyboard {
    /// 0 letters, 1 digits, 2 signs.
    pub plane: usize,
    /// The gamepad chose the plane, so letting go of the stick may reset it.
    pad_plane: bool,
    /// Third of the keyboard the gamepad types in.
    section: usize,
    /// Key within the section, as a position clockwise around the middle one.
    direction: Option<usize>,
    pub(super) pressed: HashSet<Cap>,
    /// Copy of the real keys that are held.
    pub(super) keys: HashSet<KeyCode>,
}

impl Default for OnScreenKeyboard {
    fn default() -> Self {
        Self {
            plane: 0,
            pad_plane: false,
            section: 1,
            direction: None,
            pressed: HashSet::new(),
            keys: HashSet::new(),
        }
    }
}

impl OnScreenKeyboard {
    /// The key at a position; row 0 is the top one.
    pub fn cap(&self, row: usize, column: usize) -> Cap {
        match PLANES[self.plane][row][column] {
            b'L' => Cap::LeftShift,
            b'R' => Cap::RightShift,
            char => Cap::Char(char),
        }
    }

    /// Whether the key is pressed, here or on the real keyboard.
    pub fn lit(&self, row: usize, column: usize) -> bool {
        let cap = self.cap(row, column);
        self.pressed.contains(&cap) || cap.key().is_some_and(|key| self.keys.contains(&key))
    }

    /// Third of the keyboard, 0 to 2, in which the gamepad types.
    pub fn pad_section(&self) -> usize {
        self.section
    }

    /// Row and column of the key the gamepad points at.
    pub fn pad_cap(&self) -> Option<(usize, usize)> {
        let (column, row) = match self.direction? {
            0 => (1, 1),
            1 => (2, 0),
            2 => (3, 0),
            3 => (2, 1),
            4 => (3, 2),
            5 => (2, 2),
            6 => (1, 2),
            7 => (0, 2),
            8 => (0, 1),
            9 => (0, 0),
            _ => (1, 0),
        };
        Some((row, column + 3 * self.section))
    }

    pub(super) fn shift(&self) -> [bool; 2] {
        [
            (Cap::LeftShift, KeyCode::ShiftLeft),
            (Cap::RightShift, KeyCode::ShiftRight),
        ]
        .map(|(cap, key)| self.pressed.contains(&cap) || self.keys.contains(&key))
    }

    /// Presses a key by mouse or finger and returns what it types.
    pub(super) fn press(&mut self, cap: Cap) -> Option<u8> {
        let [left, right] = self.shift();
        let char = cap.typed(left || right);
        if left && cap == Cap::RightShift {
            self.plane = (self.plane + 1) % 3;
            self.pad_plane = false;
        } else if right && cap == Cap::LeftShift {
            self.plane = (self.plane + 2) % 3;
            self.pad_plane = false;
        }
        char
    }

    /// What the gamepad types when button A, or with shift button B, is released.
    pub(super) fn pad_char(&self, shift: bool) -> Option<u8> {
        let (row, column) = self.pad_cap()?;
        self.cap(row, column).typed(shift)
    }

    /// Follows the left stick: with a typing button held it points at a key, else it
    /// chooses the section and the plane.
    pub(super) fn follow_stick(&mut self, stick: [i16; 2], typing: bool, moved: Option<PadOutput>) {
        let [x, y] = stick.map(i32::from);
        if typing {
            self.direction = Some(direction(x, y));
            return;
        }
        self.direction = None;
        let moved_axis = match moved {
            Some(PadOutput::Axis(axis, _)) => Some(axis),
            _ => None,
        };
        if matches!(moved_axis, None | Some(0)) {
            self.section = (1 + (x > 10000) as usize) - (x < -10000) as usize;
        }
        if matches!(moved_axis, None | Some(1)) {
            if y < -10000 {
                self.plane = 1;
                self.pad_plane = true;
            } else if y > 10000 {
                self.plane = 2;
                self.pad_plane = true;
            } else if self.pad_plane {
                self.plane = 0;
            }
        }
    }
}

/// Key a stick points at: 0 in the middle, 1 to 5 from top to bottom on the right,
/// 6 to 10 from bottom to top on the left.
fn direction(x: i32, y: i32) -> usize {
    if x.abs() <= 20000 && y.abs() <= 20000 {
        return 0;
    }
    let sector = |x: i32, y: i32| {
        let angle = (y as f64).atan2(x as f64).to_degrees() as i32;
        [-54, -18, 18, 54]
            .iter()
            .filter(|&&bound| angle >= bound)
            .count()
    };
    if x < 0 {
        6 + sector(-x, -y)
    } else {
        1 + sector(x, y)
    }
}
