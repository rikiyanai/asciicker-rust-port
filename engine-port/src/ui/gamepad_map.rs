//! The screen on which every input of a gamepad gets its meaning. Port of the screen in
//! C++ `gamepad.cpp`; what the bytes of a mapping mean is in [`crate::input::mapping`].

use std::time::Duration;

use bevy::prelude::Resource;

use super::cells::{Blit, Clip, Rect, UiCells};
use super::sprites;
use crate::input::mapping::Mapping;
use crate::input::{Phase, ScreenInput, ScreenKey};
use crate::render::sprite_atlas::SpriteAtlas;

const UNUSED: u8 = 0xFF;
/// The lowest byte that maps an axis to a whole stick or the directional pad.
const SPECIAL: u8 = 0xFC;
const BUTTON: u8 = 0x80;
const NEGATIVE: u8 = 0x40;
const NUMBER: u8 = 0x3F;

/// By axis, first the negative half.
const HALF_AXES: [&[u8; 2]; 12] = [
    b"Ll", b"Lr", b"Lu", b"Ld", b"Rl", b"Rr", b"Ru", b"Rd", b"Lt", b"Lt", b"Rt", b"Rt",
];
const BUTTONS: [&[u8; 2]; 15] = [
    b"A ", b"B ", b"X ", b"Y ", b"E ", b"G ", b"F ", b"L ", b"R ", b"Ls", b"Rs", b"Du", b"Dd",
    b"Dl", b"Dr",
];
/// From 0xFC on.
const SPECIALS: [&[u8; 5]; 3] = [b"D-Pad", b"R-Joy", b"L-Joy"];

/// Where the outputs are on the picture, for the Xbox and the PS5 pad. Rows of the
/// picture count from the top here and below.
#[rustfmt::skip]
const HALF_AXES_AT: [[[i32; 2]; 12]; 2] = [
    [
        [10, 14], [16, 14], [13, 11], [13, 17], [28, 20], [34, 20],
        [31, 17], [31, 23], [16, 8], [16, 8], [34, 8], [34, 8],
    ],
    [
        [16, 20], [22, 20], [19, 17], [19, 23], [28, 20], [34, 20],
        [31, 17], [31, 23], [16, 8], [16, 8], [34, 8], [34, 8],
    ],
];
#[rustfmt::skip]
const BUTTONS_AT: [[[i32; 2]; 15]; 2] = [
    [
        [37, 17], [40, 14], [34, 14], [37, 11], [21, 14], [25, 12], [29, 14], [13, 14],
        [31, 20], [13, 9], [37, 9], [19, 17], [19, 23], [16, 20], [22, 20],
    ],
    [
        [37, 17], [40, 14], [34, 14], [37, 11], [17, 10], [25, 19], [33, 10], [19, 20],
        [31, 20], [13, 9], [37, 9], [13, 11], [13, 17], [10, 14], [16, 14],
    ],
];
/// Changes between the two pads.
const SWAP_AT: [i32; 2] = [16, 17];
const SWAP_STEPS: i32 = 16;
const SWAP_STEP: Duration = Duration::from_micros(16_384);

/// A rectangle of the sheet: column, row from the top, width and height.
type Part = [i32; 4];

const TOUCHPAD: Part = [18, 1, 15, 6];
const SLOT: Part = [42, 45, 4, 3];
const DRAGGED: Part = [42, 41, 4, 3];
const LONG_SLOT: Part = [42, 49, 4, 3];
const FOCUS: Part = [41, 1, 4, 3];
const SPECIAL_FOCUS: Part = [43, 56, 7, 3];
const LIT_CLEAR: Part = [43, 56, 7, 3];
const LIT_WORD: Part = [41, 53, 6, 3];
/// Clear, reset and quit, which are where they are on the sheet.
const WORDS: [Part; 3] = [[22, 23, 7, 3], [7, 23, 6, 3], [38, 23, 7, 3]];

/// When a piece of the pad is drawn, and what moves it.
#[derive(Clone, Copy)]
enum Look {
    Fixed,
    /// By number of its first axis.
    Stick(usize),
    /// Lit while the button is down.
    LitStick(usize, usize),
    Lit(usize),
    /// Filled from the inside as far as the axis goes.
    LeftTrigger,
    RightTrigger,
    /// Comes up from behind the body.
    Touchpad,
}

struct Piece {
    part: Part,
    /// On the two pads.
    at: [[i32; 2]; 2],
    look: Look,
}

const fn piece(part: Part, xbox: [i32; 2], ps5: [i32; 2], look: Look) -> Piece {
    Piece {
        part,
        at: [xbox, ps5],
        look,
    }
}

use Look::*;
const PIECES: [Piece; 34] = [
    piece([8, 8, 35, 19], [8, 8], [8, 8], Fixed),
    piece([4, 27, 11, 12], [4, 20], [4, 20], Fixed),
    piece([36, 27, 11, 12], [36, 20], [36, 20], Fixed),
    piece([1, 1, 7, 7], [10, 11], [16, 17], Fixed),
    piece([33, 51, 7, 7], [28, 17], [28, 17], Fixed),
    piece(TOUCHPAD, [18, 1], [18, 10], Touchpad),
    piece([26, 28, 9, 10], [15, 16], [9, 10], Fixed),
    piece([16, 28, 9, 10], [33, 10], [33, 10], Fixed),
    piece([1, 26, 3, 4], [20, 13], [16, 9], Fixed),
    piece([1, 30, 3, 4], [28, 13], [32, 9], Fixed),
    piece([1, 34, 3, 4], [24, 11], [24, 18], Fixed),
    piece([2, 9, 5, 5], [11, 12], [17, 18], Stick(0)),
    piece([34, 39, 5, 5], [29, 18], [29, 18], Stick(2)),
    piece([2, 15, 5, 5], [11, 12], [17, 18], LitStick(0, 7)),
    piece([34, 45, 5, 5], [29, 18], [29, 18], LitStick(2, 8)),
    piece([46, 6, 4, 4], [15, 19], [9, 13], Lit(13)),
    piece([46, 10, 4, 4], [20, 19], [14, 13], Lit(14)),
    piece([47, 1, 3, 4], [18, 16], [12, 10], Lit(11)),
    piece([47, 14, 3, 5], [18, 21], [12, 15], Lit(12)),
    piece([47, 35, 3, 4], [36, 16], [36, 16], Lit(0)),
    piece([47, 39, 3, 4], [39, 13], [39, 13], Lit(1)),
    piece([47, 27, 3, 4], [33, 13], [33, 13], Lit(2)),
    piece([47, 31, 3, 4], [36, 10], [36, 10], Lit(3)),
    piece([47, 43, 3, 4], [20, 13], [16, 9], Lit(4)),
    piece([47, 47, 3, 4], [28, 13], [32, 9], Lit(6)),
    piece([47, 51, 3, 4], [24, 11], [24, 18], Lit(5)),
    piece([12, 1, 6, 2], [12, 7], [12, 7], Fixed),
    piece([2, 21, 6, 2], [12, 7], [12, 7], LeftTrigger),
    piece([33, 1, 6, 2], [33, 7], [33, 7], Fixed),
    piece([43, 21, 6, 2], [33, 7], [33, 7], RightTrigger),
    piece([11, 3, 5, 2], [11, 8], [11, 8], Fixed),
    piece([1, 23, 5, 2], [11, 8], [11, 8], Lit(9)),
    piece([35, 3, 5, 2], [35, 8], [35, 8], Fixed),
    piece([45, 23, 5, 2], [35, 8], [35, 8], Lit(10)),
];

/// Rows of inputs beside the pad for every column that is added there.
const SIDE_ROWS: i32 = 6;
const INPUT_HEIGHT: i32 = 3;
/// From an input to the slot for its output, and from the first slot of an axis to the
/// second.
const TO_SLOT: i32 = 9;
const SLOT_STEP: i32 = 3;

/// Where everything is on the grid.
struct Layout {
    /// Upper left corner of the picture.
    origin: [i32; 2],
    /// Lower left corners of the axes and of the buttons.
    axes: Vec<[i32; 2]>,
    buttons: Vec<[i32; 2]>,
}

impl Layout {
    fn new([width, height]: [i32; 2], axes: usize, buttons: usize) -> Self {
        let (axis_count, button_count) = (axes as i32, buttons as i32);
        let (side, rows, [total_width, total_height]) =
            Self::shape([width, height], axis_count, button_count);
        // The picture has a margin, except for the triggers.
        let x = (width - total_width) / 2 - 4;
        let y = height - (height - total_height) / 2 + 8 - 2;

        let mut columns = [4, 17, 30, 45, 58, 71, 84];
        let mut first_row = 35 - (8 - SIDE_ROWS) * INPUT_HEIGHT;
        if side > 0 {
            columns[..3].iter_mut().for_each(|x| *x += 2);
            first_row -= INPUT_HEIGHT * SIDE_ROWS;
        }
        let at = |(column, row): (i32, i32)| {
            [
                x + columns[column as usize],
                y - (first_row + row * INPUT_HEIGHT),
            ]
        };
        let axes = (0..axis_count).map(|row| at((2 + side, row)));
        // The axes take the last column.
        let places: Vec<(i32, i32)> = if side > 0 {
            let beside = (0..axis_count).flat_map(|row| (3..2 + side).map(move |c| (c, row)));
            let last = SIDE_ROWS + rows;
            let below_axes =
                (axis_count..last).flat_map(|row| (3..3 + side).map(move |c| (c, row)));
            let below = (SIDE_ROWS..last)
                .rev()
                .flat_map(|row| (0..3).map(move |c| (c, row)));
            beside
                .chain(below_axes)
                .chain(below)
                .take(buttons)
                .collect()
        } else {
            let row = |row| (0..if row < axis_count { 2 } else { 3 }).map(move |c| (c, row));
            (0..).flat_map(row).take(buttons).collect()
        };
        Self {
            origin: [x, y],
            axes: axes.collect(),
            buttons: places.into_iter().map(at).collect(),
        }
    }

    /// Columns beside the pad, rows below it and the size of it all: what fits, and of
    /// that the first.
    fn shape(size: [i32; 2], axes: i32, buttons: i32) -> (i32, i32, [i32; 2]) {
        let aspect = |[width, height]: [i32; 2]| (width as f32 / height as f32).ln();
        let count = axes + buttons;
        let mut best = (0, 0, [0, 0]);
        let mut best_error = f32::INFINITY;
        for side in 0..5 {
            if side * SIDE_ROWS >= count + SIDE_ROWS {
                break;
            }
            let rows = (count - SIDE_ROWS * side + 2 + side) / (3 + side);
            let rows = match side {
                0 => rows.max(axes),
                _ => rows.max(axes - SIDE_ROWS),
            };
            let width = 43 + if side > 0 { 16 + 13 * (side - 1) } else { 0 };
            let height = if rows != 0 { 26 + 3 * rows } else { 24 };
            let height = height - (8 - SIDE_ROWS) * INPUT_HEIGHT;
            let error = (aspect([width, height]) - aspect(size)).abs();
            if error < best_error {
                best_error = error;
                best = (side, rows, [width, height]);
            }
            if width <= size[0] && height <= size[1] {
                break;
            }
        }
        best
    }

    /// The lower left corner of the slot for an input.
    fn slot(&self, input: usize) -> [i32; 2] {
        let ([x, y], step) = match input.checked_sub(2 * self.axes.len()) {
            None => (self.axes[input / 2], input as i32 % 2 * SLOT_STEP),
            Some(button) => (self.buttons[button], 0),
        };
        [x + TO_SLOT + step, y]
    }

    fn place(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        [self.origin[0] + x, self.origin[1] - y]
    }

    /// Lower left corner of a part that is where it is on the sheet.
    fn place_part(&self, [x, y, _, height]: Part) -> [i32; 2] {
        self.place([x, y + height - 1])
    }

    fn word(&self, word: usize, [x, y]: [i32; 2]) -> bool {
        let [left, bottom] = self.place_part(WORDS[word]);
        let [.., width, height] = WORDS[word];
        (left..left + width).contains(&x) && (bottom..bottom + height).contains(&y)
    }
}

/// Upper left corner of the picture on a grid of this size.
pub fn origin(size: [i32; 2], mapping: &Mapping) -> [i32; 2] {
    Layout::new(size, mapping.axes(), mapping.buttons()).origin
}

fn distance([ax, ay]: [i32; 2], [bx, by]: [i32; 2]) -> i32 {
    (ax - bx).pow(2) + (ay - by).pow(2)
}

/// The last of the nearest candidates that is close to a cell.
fn nearest<T>(cell: [i32; 2], candidates: impl Iterator<Item = (T, [i32; 2])>) -> Option<T> {
    let near = candidates.filter(|(_, at)| distance(*at, cell) <= 2);
    near.reduce(|best, next| {
        if distance(next.1, cell) <= distance(best.1, cell) {
            next
        } else {
            best
        }
    })
    .map(|(found, _)| found)
}

/// The byte for each half of an axis, in the order of [`HALF_AXES`].
fn half_axis(i: usize) -> u8 {
    (i / 2) as u8 | if i.is_multiple_of(2) { NEGATIVE } else { 0 }
}

/// The name on a slot. Whole sticks are written over two slots.
fn name(output: u8) -> Option<&'static [u8; 2]> {
    let number = (output & NUMBER) as usize;
    if output >= SPECIAL {
        None
    } else if output & BUTTON != 0 {
        BUTTONS.get(number).copied()
    } else {
        let half = 2 * number + (output & NEGATIVE == 0) as usize;
        HALF_AXES.get(half).copied()
    }
}

fn is_special(output: u8) -> bool {
    (SPECIAL..UNUSED).contains(&output)
}

/// What a finger or the mouse holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// One of the words at the center.
    Word(usize),
    /// An output, to be dragged to a slot.
    Output(u8),
    Nothing,
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    id: usize,
    from: [i32; 2],
    at: [i32; 2],
    grip: Grip,
}

/// The name of an output that is being typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typing {
    First,
    /// After this letter.
    Second(u8),
}

#[derive(Resource)]
pub struct GamepadScreen {
    sheet: SpriteAtlas,
    /// Shows the PS5 pad instead of the Xbox pad.
    is_ps5: bool,
    /// The pad changes since then.
    swapped_at: Option<Duration>,
    focus: usize,
    typing: Option<Typing>,
    contact: Option<Contact>,
    /// Which inputs were pressed the last time.
    pressed: Vec<bool>,
    /// Size of the grid and time of the last frame.
    size: [i32; 2],
    now: Duration,
}

impl Default for GamepadScreen {
    fn default() -> Self {
        Self {
            sheet: sprites::load(include_bytes!("../../assets/sprites/gamepad.xp")),
            is_ps5: false,
            swapped_at: None,
            focus: 0,
            typing: None,
            contact: None,
            pressed: Vec::new(),
            size: [0, 0],
            now: Duration::ZERO,
        }
    }
}

impl GamepadScreen {
    pub fn open(&mut self) {
        self.focus = 0;
        self.typing = None;
        self.contact = None;
        self.pressed.clear();
    }

    pub fn is_ps5(&self) -> bool {
        self.is_ps5
    }

    /// The input that keys change.
    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn typing(&self) -> Option<Typing> {
        self.typing
    }

    pub fn grip(&self) -> Option<Grip> {
        self.contact.map(|contact| contact.grip)
    }

    /// The focus goes to what is pressed on the gamepad.
    pub fn follow(&mut self, mapping: &Mapping) {
        let axes = (0..mapping.axes()).flat_map(|axis| {
            let value = i32::from(mapping.raw_axis(axis));
            [value <= -16384, value >= 16384]
        });
        let buttons = mapping.inputs()[2 * mapping.axes()..].iter();
        let pressed: Vec<bool> = axes.chain(buttons.map(|&value| value >= 16384)).collect();
        if self.pressed.len() != pressed.len() {
            // Another gamepad, or none.
            self.open();
        } else if self.typing.is_none() {
            let is_new = |&i: &usize| pressed[i] && !self.pressed[i];
            if let Some(input) = (0..pressed.len()).rfind(is_new) {
                self.focus = input;
            }
        }
        self.pressed = pressed;
    }

    /// Returns whether to close the screen.
    pub fn input(&mut self, mapping: &mut Mapping, input: ScreenInput) -> bool {
        if self.swapped_at.is_some() || self.size == [0, 0] {
            return false;
        }
        self.follow(mapping);
        match input {
            ScreenInput::Pointer { id, phase, cell } => self.touch(mapping, id, phase, cell),
            _ if self.contact.is_some() => false,
            ScreenInput::Key(key) => self.key(mapping, key),
            ScreenInput::Char(c) => self.char(mapping, c),
            _ => false,
        }
    }

    fn layout(&self, mapping: &Mapping) -> Layout {
        Layout::new(self.size, mapping.axes(), mapping.buttons())
    }

    fn swap(&mut self) {
        self.is_ps5 = !self.is_ps5;
        self.swapped_at = Some(self.now);
    }

    fn key(&mut self, mapping: &mut Mapping, key: ScreenKey) -> bool {
        match key {
            ScreenKey::Escape | ScreenKey::Backspace => return self.typing.is_none(),
            ScreenKey::Enter if self.can_type(mapping) => {
                self.typing = match self.typing {
                    None => Some(Typing::First),
                    Some(typing) => {
                        // The two outputs with one letter that others begin with.
                        let button = match typing {
                            Typing::Second(b'L') => Some(7),
                            Typing::Second(b'R') => Some(8),
                            _ => None,
                        };
                        if let Some(button) = button {
                            self.assign(mapping, BUTTON | button);
                        }
                        None
                    }
                };
            }
            ScreenKey::Up | ScreenKey::Down | ScreenKey::Left | ScreenKey::Right => {
                self.move_focus(mapping, key);
            }
            _ => {}
        }
        false
    }

    fn char(&mut self, mapping: &mut Mapping, c: u8) -> bool {
        let is_typing = self.typing.is_some();
        match c.to_ascii_uppercase() {
            b'\\' | b'Q' => return !is_typing,
            b'Z' if !is_typing => self.swap(),
            b'C' if !is_typing => clear(mapping),
            b'I' if !is_typing => reset(mapping),
            b'Z' | b'C' | b'I' => {}
            b' ' if !is_typing => self.cycle(mapping),
            b' ' => {}
            c if self.can_type(mapping) => self.type_name(mapping, c),
            _ => {}
        }
        false
    }

    /// Only slots that are not part of a whole stick have a name of their own.
    fn can_type(&self, mapping: &Mapping) -> bool {
        let bytes = mapping.bytes();
        bytes
            .get(self.focus)
            .is_some_and(|&output| !is_special(output))
    }

    fn assign(&self, mapping: &mut Mapping, output: u8) {
        let mut bytes = mapping.bytes().to_vec();
        bytes[self.focus] = output;
        mapping.set_bytes(&bytes);
    }

    fn type_name(&mut self, mapping: &mut Mapping, c: u8) {
        let axes = HALF_AXES.iter().enumerate();
        let axes = axes.map(|(i, name)| (half_axis(i), name));
        let buttons = BUTTONS.iter().enumerate();
        let buttons = buttons.map(|(i, name)| (BUTTON | i as u8, name));
        let fits = |name: &[u8; 2]| match self.typing {
            Some(Typing::Second(first)) => name[0] == first && name[1].to_ascii_uppercase() == c,
            _ => name[0] == c,
        };
        let found = axes.chain(buttons).find(|(_, name)| fits(name));
        let Some((output, _)) = found else { return };
        let is_done = matches!(self.typing, Some(Typing::Second(_))) || !b"LRD".contains(&c);
        if is_done {
            self.typing = None;
            self.assign(mapping, output);
        } else {
            self.typing = Some(Typing::Second(c));
        }
    }

    /// Clear the slot, or go through the whole sticks if the axis is not used.
    fn cycle(&self, mapping: &mut Mapping) {
        let mut bytes = mapping.bytes().to_vec();
        let Some(&output) = bytes.get(self.focus) else {
            return;
        };
        let pair = self.focus & !1..(self.focus | 1) + 1;
        if output < SPECIAL || self.focus >= 2 * mapping.axes() {
            bytes[self.focus] = UNUSED;
        } else if bytes[pair.start] == bytes[pair.end - 1] {
            bytes[pair].fill(next_special(output));
        }
        mapping.set_bytes(&bytes);
    }

    fn move_focus(&mut self, mapping: &Mapping, key: ScreenKey) {
        match self.typing {
            Some(Typing::Second(_)) if key == ScreenKey::Left => {
                self.typing = Some(Typing::First);
                return;
            }
            _ => self.typing = None,
        }
        let layout = self.layout(mapping);
        let count = mapping.bytes().len();
        if self.focus >= count {
            return;
        }
        let from = layout.slot(self.focus);
        let is_there = |[x, y]: [i32; 2]| match key {
            ScreenKey::Left => x < from[0],
            ScreenKey::Right => x > from[0],
            ScreenKey::Down => y < from[1],
            _ => y > from[1],
        };
        let inputs = (0..count).filter(|&input| is_there(layout.slot(input)));
        let nearest = inputs.min_by_key(|&input| distance(layout.slot(input), from));
        self.focus = nearest.unwrap_or(self.focus);
    }

    fn touch(&mut self, mapping: &mut Mapping, id: usize, phase: Phase, at: [i32; 2]) -> bool {
        let layout = self.layout(mapping);
        let Some(contact) = &mut self.contact else {
            if phase == Phase::Begin && self.typing.is_none() {
                self.contact = Some(Contact {
                    id,
                    from: at,
                    at,
                    grip: self.grab(mapping, &layout, at),
                });
            }
            return false;
        };
        if contact.id != id || phase == Phase::Begin {
            return false;
        }
        contact.at = at;
        let contact = *contact;
        match phase {
            Phase::Move => {
                if matches!(contact.grip, Grip::Word(word) if !layout.word(word, at)) {
                    self.contact = None;
                }
                false
            }
            Phase::End => {
                self.contact = None;
                self.release(mapping, &layout, contact)
            }
            _ => {
                self.contact = None;
                false
            }
        }
    }

    fn grab(&self, mapping: &mut Mapping, layout: &Layout, at: [i32; 2]) -> Grip {
        if let Some(word) = (0..WORDS.len()).find(|&word| layout.word(word, at)) {
            return Grip::Word(word);
        }
        let pad = self.is_ps5 as usize;
        let axes = HALF_AXES_AT[pad].into_iter().enumerate();
        let axes = axes.map(|(i, place)| (half_axis(i), place));
        let buttons = BUTTONS_AT[pad].into_iter().enumerate();
        let buttons = buttons.map(|(i, place)| (BUTTON | i as u8, place));
        let outputs = axes.chain(buttons);
        let outputs = outputs.map(|(output, place)| (output, layout.place(place)));
        if let Some(output) = nearest(at, outputs) {
            return Grip::Output(output);
        }

        // A slot of an axis that is not used or a whole stick goes on to the next one.
        let mut bytes = mapping.bytes().to_vec();
        let is_whole = |&input: &usize| {
            let first = input & !1;
            bytes[first] >= SPECIAL && bytes[first] == bytes[first + 1]
        };
        let slots = (0..2 * mapping.axes()).filter(is_whole);
        let slots = slots.map(|input| (input, layout.slot(input).map(|v| v + 1)));
        if let Some(input) = nearest(at, slots) {
            let first = input & !1;
            let is_focused =
                self.focus == input || self.focus & !1 == first && bytes[first] != UNUSED;
            if is_focused {
                let next = next_special(bytes[first]);
                bytes[first..first + 2].fill(next);
                mapping.set_bytes(&bytes);
            }
        }
        Grip::Nothing
    }

    fn release(&mut self, mapping: &mut Mapping, layout: &Layout, contact: Contact) -> bool {
        let Contact { from, at, grip, .. } = contact;
        let is_click = at == from;
        let (output, offset) = match grip {
            Grip::Word(word) if layout.word(word, at) => {
                match word {
                    0 => clear(mapping),
                    1 => reset(mapping),
                    _ => return true,
                }
                return false;
            }
            _ if is_click && at == layout.place(SWAP_AT) => {
                self.swap();
                return false;
            }
            Grip::Output(output) => (output, 0),
            // A click on a slot selects and then clears it.
            _ if is_click => (UNUSED, 1),
            _ => return false,
        };
        let bytes = mapping.bytes();
        let slots = (0..bytes.len()).filter(|&input| !is_special(bytes[input]));
        let slots = slots.map(|input| (input, layout.slot(input).map(|v| v + offset)));
        if let Some(input) = nearest(at, slots) {
            let was_focused = self.focus == input;
            self.focus = input;
            if output != UNUSED || was_focused {
                self.assign(mapping, output);
            }
        }
        false
    }

    pub fn paint(&mut self, cells: &mut UiCells, mapping: &Mapping, now: Duration, dither: i32) {
        self.follow(mapping);
        self.size = [cells.width(), cells.height()];
        self.now = now;
        let layout = self.layout(mapping);
        self.paint_pad(cells, mapping, &layout, dither);
        self.paint_inputs(cells, mapping, &layout, dither);

        if let Some(Contact {
            grip: Grip::Word(word),
            ..
        }) = self.contact
        {
            let lit = if word == 0 { LIT_CLEAR } else { LIT_WORD };
            let [x, y, ..] = WORDS[word];
            let [x, y] = layout.place([x, y + lit[3] - 1]);
            self.blit(cells, lit, x, y, dither);
        }
        if self.focus < mapping.bytes().len() {
            self.paint_focus(cells, mapping, &layout, dither);
        }
        if let Some(Contact {
            grip: Grip::Output(output),
            at: [x, y],
            ..
        }) = self.contact
        {
            self.blit(cells, DRAGGED, x, y, dither);
            write(cells, x + 1, y + 1, name(output).unwrap());
        }
    }

    fn blit(&self, cells: &mut UiCells, part: Part, x: i32, y: i32, dither: i32) {
        let [left, top, width, height] = part;
        let bottom = self.sheet.frame_size[1] as i32 - top - height;
        let how = Blit {
            clip: Clip::Source(Rect {
                x0: left,
                y0: bottom,
                x1: left + width,
                y1: bottom + height,
            }),
            dither,
            ..Default::default()
        };
        cells.blit(&self.sheet, 0, x, y, how);
    }

    fn paint_pad(&mut self, cells: &mut UiCells, mapping: &Mapping, layout: &Layout, dither: i32) {
        let steps = self.swapped_at.map_or(SWAP_STEPS, |start| {
            let elapsed = self.now.saturating_sub(start);
            (elapsed.as_micros() / SWAP_STEP.as_micros()) as i32
        });
        if steps >= SWAP_STEPS {
            self.swapped_at = None;
        }
        let steps = steps.min(SWAP_STEPS);
        let is_down = |button| mapping.button_output(button) > 32767 / 2;
        for piece in &PIECES {
            let mut part = piece.part;
            let height = part[3];
            let [now, before] = [self.is_ps5, !self.is_ps5]
                .map(|is_ps5| piece.at[is_ps5 as usize])
                .map(|[x, y]| layout.place([x, y + height - 1]));
            let mut at =
                [0, 1].map(|i| (now[i] * steps + before[i] * (SWAP_STEPS - steps)) / SWAP_STEPS);
            match piece.look {
                Fixed => {}
                Lit(button) | LitStick(_, button) if !is_down(button) => continue,
                Lit(_) => {}
                Stick(axis) | LitStick(axis, _) => {
                    let way = |axis| i32::from(mapping.axis_output(axis)) * 2 / 22000;
                    if mapping.axes() > axis {
                        at[0] += way(axis);
                    }
                    if mapping.axes() > axis + 1 {
                        at[1] -= way(axis + 1);
                    }
                }
                LeftTrigger | RightTrigger => {
                    let is_left = matches!(piece.look, LeftTrigger);
                    let axis = if is_left { 4 } else { 5 };
                    // Two of its cells are always filled.
                    let free = part[2] - 2;
                    let hidden = free - i32::from(mapping.axis_output(axis)) * free / 32767;
                    part[2] -= hidden;
                    if !is_left {
                        part[0] += hidden;
                        at[0] += hidden;
                    }
                }
                Touchpad => {
                    let hidden = at[1] - layout.place([0, piece.at[1][1] + height - 1])[1];
                    if !(0..height).contains(&hidden) {
                        continue;
                    }
                    part[1] += hidden;
                    part[3] -= hidden;
                }
            }
            self.blit(cells, part, at[0], at[1], dither);
        }
    }

    fn paint_inputs(&self, cells: &mut UiCells, mapping: &Mapping, layout: &Layout, dither: i32) {
        // The pictures of both show nine states, in three columns.
        let paint = |cells: &mut UiCells, [x, y]: [i32; 2], top, state: i32, number: usize| {
            let part = [1 + state / 3 * 10, top + state % 3 * 3, 10, 3];
            self.blit(cells, part, x, y, dither);
            write(
                cells,
                x + 2,
                y + 1,
                &[number / 10, number % 10].map(|digit| b'0' + digit as u8),
            );
        };
        let bytes = mapping.bytes();
        let paint_slot = |cells: &mut UiCells, input: usize| {
            let [x, y] = layout.slot(input);
            self.blit(cells, SLOT, x, y, dither);
            if let Some(name) = name(bytes[input]) {
                write(cells, x + 1, y + 1, name);
            }
        };
        for (axis, &at) in layout.axes.iter().enumerate() {
            let state = i32::from(mapping.raw_axis(axis)) * 9 / 2 / 32767 + 4;
            paint(cells, at, 40, state, axis);
            let output = bytes[2 * axis];
            if is_special(output) && output == bytes[2 * axis + 1] {
                let [x, y] = layout.slot(2 * axis);
                self.blit(cells, SLOT, x, y, dither);
                self.blit(cells, LONG_SLOT, x + SLOT_STEP, y, dither);
                write(cells, x + 1, y + 1, SPECIALS[(output - SPECIAL) as usize]);
            } else {
                paint_slot(cells, 2 * axis);
                paint_slot(cells, 2 * axis + 1);
            }
        }
        for (button, &at) in layout.buttons.iter().enumerate() {
            let input = 2 * layout.axes.len() + button;
            let state = (i32::from(mapping.inputs()[input]) * 8 + 16384) / 32767;
            paint(cells, at, 50, state, button);
            paint_slot(cells, input);
        }
    }

    fn paint_focus(&self, cells: &mut UiCells, mapping: &Mapping, layout: &Layout, dither: i32) {
        let (part, input) = match is_special(mapping.bytes()[self.focus]) {
            true => (SPECIAL_FOCUS, self.focus & !1),
            false => (FOCUS, self.focus),
        };
        let [x, y] = layout.slot(input);
        self.blit(cells, part, x, y, dither);
        if let Some(typing) = self.typing {
            let cursor = match self.now.as_millis() % 500 {
                0..250 => 219,
                _ => b' ',
            };
            let text = match typing {
                Typing::First => [cursor, b' '],
                Typing::Second(first) => [first, cursor],
            };
            write(cells, x + 1, y + 1, &text);
        }
    }
}

/// Unused, left stick, right stick, directional pad and again from the beginning.
fn next_special(output: u8) -> u8 {
    match output - 1 {
        next if next < SPECIAL => UNUSED,
        next => next,
    }
}

fn clear(mapping: &mut Mapping) {
    mapping.set_bytes(&vec![UNUSED; mapping.bytes().len()]);
}

fn reset(mapping: &mut Mapping) {
    let default = mapping.default_bytes().to_vec();
    mapping.set_bytes(&default);
}

/// Change the characters, but not the colors.
fn write(cells: &mut UiCells, x: i32, y: i32, text: &[u8]) {
    for (x, &c) in (x..).zip(text) {
        if let Some(cell) = cells.cell_mut(x, y) {
            cell.gl = c;
        }
    }
}
