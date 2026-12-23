//! What is on the screen besides the entries of the main menu: logo, loading and the
//! text to type.

use std::time::Duration;

use bevy::prelude::Resource;

use crate::input::keyboard::Cap;
use crate::input::{OnScreenKeyboard, Phase, ScreenInput, ScreenKey};
use crate::render::sprite_atlas::SpriteAtlas;
use crate::ui::keyboard::{KeyboardLook, KeyboardPainter};
use crate::ui::{Blit, Font1, FontSkin, UiCells, color, sprites};

const LOADING_ROW: i32 = 5;
const DOTS: usize = 10;

#[derive(Resource)]
pub struct Logo(SpriteAtlas);

impl Default for Logo {
    fn default() -> Self {
        Self(sprites::load(include_bytes!(
            "../../../assets/sprites/asciicker.xp"
        )))
    }
}

impl Logo {
    pub fn paint(&self, cells: &mut UiCells) {
        let [width, height] = self.0.frame_size.map(|size| size as i32);
        let x = (cells.width() - width) / 2;
        let y = cells.height() - 5 - height / 2;
        cells.blit(&self.0, 0, x, y, Blit::default());
    }
}

/// `progress` goes from 0 to 1.
pub fn paint_loading(cells: &mut UiCells, font: &Font1, progress: f32) {
    let x = (cells.width() - Font1::size("LOADING")[0]) / 2;
    font.paint(cells, x, LOADING_ROW, "LOADING", FontSkin::Pink);

    let [width, height] = Font1::size([b'.'; DOTS]);
    let x = (cells.width() - width) / 2;
    let done = ((DOTS as f32 * progress + 0.5) as usize).min(DOTS);
    let dots = |count| vec![b'.'; count];
    let y = LOADING_ROW - height;
    font.paint(cells, x, y, dots(done), FontSkin::Gold);
    let x = x + width / DOTS as i32 * done as i32;
    font.paint(cells, x, y, dots(DOTS - done), FontSkin::Grey);
}

/// A change of the picture that dissolves into the new one.
#[derive(Debug, Default)]
pub struct Dissolve(Duration);

impl Dissolve {
    const STEP: Duration = Duration::from_micros(16_666);

    pub fn start(&mut self, steps: u32) {
        self.0 = steps * Self::STEP;
    }

    pub fn advance(&mut self, delta: Duration) {
        self.0 = self.0.saturating_sub(delta);
    }

    /// As in [`Blit::dither`].
    pub fn dither(&self) -> i32 {
        (self.0.as_micros() / Self::STEP.as_micros()) as i32 / 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryEnd {
    Accepted,
    Dropped,
}

/// One line of text, typed on a keyboard, on the one on the screen or with a gamepad.
#[derive(Debug, Default)]
pub struct TextEntry {
    pub text: String,
    max_len: usize,
    keyboard: OnScreenKeyboard,
    /// The next letter will be a capital.
    shift: bool,
    /// Key the gamepad is on.
    focus: Option<(usize, usize)>,
    /// Mouse button or finger that is down, and the key below.
    held: Option<(usize, (usize, usize))>,
}

impl TextEntry {
    pub fn new(text: String, max_len: usize) -> Self {
        Self {
            text,
            max_len,
            ..Default::default()
        }
    }

    /// Whether it belongs to the keyboard on the screen, and what came of it.
    pub fn input(
        &mut self,
        painter: &KeyboardPainter,
        columns: i32,
        input: ScreenInput,
    ) -> (bool, Option<EntryEnd>) {
        let mut end = None;
        match input {
            ScreenInput::Char(c) => end = self.type_char(c),
            ScreenInput::Key(ScreenKey::Enter) => end = Some(EntryEnd::Accepted),
            ScreenInput::Key(ScreenKey::Escape) => end = Some(EntryEnd::Dropped),
            ScreenInput::Key(ScreenKey::Backspace) => end = self.type_char(8),
            ScreenInput::Pointer { id, phase, cell } => {
                if phase == Phase::Begin && self.held.is_none() {
                    let Some(key) = painter.key_at(columns, cell) else {
                        return (false, None);
                    };
                    self.held = Some((id, key));
                    end = self.press(key);
                } else if self.held.is_none_or(|(held, _)| held != id) {
                    return (false, None);
                } else if phase != Phase::Move {
                    self.held = None;
                }
            }
            ScreenInput::PadButton { button, down: true } => {
                let (row, column) = self.focus.unwrap_or((1, 4));
                match button {
                    0 => end = self.press((row, column)),
                    1 => {
                        self.shift = true;
                        end = self.press((row, column));
                    }
                    2 => end = self.type_char(8),
                    3 => end = Some(EntryEnd::Accepted),
                    6 => end = Some(EntryEnd::Dropped),
                    11 => self.focus = Some((row.saturating_sub(1), column)),
                    12 => self.focus = Some(((row + 1).min(2), column)),
                    13 => self.focus = Some((row, column.saturating_sub(1))),
                    14 => self.focus = Some((row, (column + 1).min(9))),
                    _ => {}
                }
            }
            _ => {}
        }
        (true, end)
    }

    fn press(&mut self, (row, column): (usize, usize)) -> Option<EntryEnd> {
        match self.keyboard.cap(row, column) {
            Cap::LeftShift => {
                self.shift = !self.shift;
                None
            }
            Cap::RightShift => {
                self.keyboard.plane = (self.keyboard.plane + 1) % 3;
                None
            }
            cap => {
                let shift = std::mem::take(&mut self.shift);
                self.type_char(cap.typed(shift)?)
            }
        }
    }

    fn type_char(&mut self, c: u8) -> Option<EntryEnd> {
        match c {
            8 => {
                self.text.pop();
            }
            b'\n' => return Some(EntryEnd::Accepted),
            _ if self.text.len() < self.max_len => self.text.push(c as char),
            _ => {}
        }
        None
    }

    pub fn paint(&self, cells: &mut UiCells, painter: &KeyboardPainter, is_cursor_on: bool) {
        let mut look = KeyboardLook {
            plane: self.keyboard.plane,
            ..Default::default()
        };
        for (row, keys) in look.lit.iter_mut().enumerate() {
            for (column, is_lit) in keys.iter_mut().enumerate() {
                let is_shift = self.keyboard.cap(row, column) == Cap::LeftShift;
                *is_lit = is_shift && self.shift
                    || self.focus == Some((row, column))
                    || self.held.is_some_and(|(_, key)| key == (row, column));
            }
        }
        painter.paint(cells, &look);

        // The end of a long text is where it is typed.
        let columns = (self.max_len as i32 + 1).min(cells.width() - 4);
        let hidden = (self.text.len() as i32 + 1 - columns).max(0) as usize;
        let x = (cells.width() - columns) / 2;
        let y = KeyboardPainter::height(cells.width()) + 1;
        for y in y - 1..=y + 1 {
            for x in x - 1..=x + columns {
                cells.put(x, y, b' ', color::BLACK, color::BLACK);
            }
        }
        let text = &self.text[hidden..];
        cells.label(x, y, text, color::WHITE, color::BLACK);
        if is_cursor_on {
            let x = x + text.len() as i32;
            cells.put(x, y, b' ', color::BLACK, color::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_typed_by_keyboard_finger_and_gamepad() {
        let painter = KeyboardPainter::default();
        let mut entry = TextEntry::new("ab".into(), 5);
        let mut input = |input| entry.input(&painter, 80, input);
        input(ScreenInput::Char(b'C'));
        input(ScreenInput::Key(ScreenKey::Backspace));

        // The upper left key is q, the shift key is at the lower left.
        let areas = painter.areas(80);
        // The keys overlap.
        let cell_of = |wanted| {
            let mut cells = areas.iter().map(|(_, [x, y, ..])| [*x, *y]);
            cells
                .find(|&cell| painter.key_at(80, cell) == Some(wanted))
                .unwrap()
        };
        for key in [(2, 0), (0, 0), (0, 0)] {
            for phase in [Phase::Begin, Phase::End] {
                let pointer = ScreenInput::Pointer {
                    id: 1,
                    phase,
                    cell: cell_of(key),
                };
                assert_eq!(input(pointer), (true, None));
            }
        }
        // The gamepad starts at g.
        for button in [14, 0, 0] {
            input(ScreenInput::PadButton { button, down: true });
        }
        let enter = input(ScreenInput::Key(ScreenKey::Enter));
        assert_eq!(enter, (true, Some(EntryEnd::Accepted)));
        assert_eq!(entry.text, "abQqh", "the sixth letter does not fit");
    }

    #[test]
    fn touches_beside_the_keys_are_for_the_menu() {
        let mut entry = TextEntry::new(String::new(), 5);
        let touch = ScreenInput::Pointer {
            id: 1,
            phase: Phase::Begin,
            cell: [3, 70],
        };
        let painter = KeyboardPainter::default();
        assert_eq!(entry.input(&painter, 80, touch), (false, None));
    }

    #[test]
    fn a_change_dissolves_within_the_steps() {
        let mut dissolve = Dissolve::default();
        assert_eq!(dissolve.dither(), 0);
        dissolve.start(20);
        assert_eq!(dissolve.dither(), 10);
        dissolve.advance(Duration::from_millis(167));
        assert_eq!(dissolve.dither(), 4);
        dissolve.advance(Duration::from_secs(1));
        assert_eq!(dissolve.dither(), 0);
    }
}
