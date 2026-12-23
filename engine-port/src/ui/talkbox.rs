//! A text in a frame with a tail that points down to who says it, and the editor for
//! it. Port of C++ `talkbox.h`.

use super::cells::{UiCells, color};
use super::lexer::{Lexer, Token};
use crate::input::Cursor;
use crate::render::types::AnsiCell;

/// A line has room for one character less, because the cursor may be behind it.
const MAX_WIDTH: i32 = 33;
pub const MAX_LINES: i32 = 7;
/// What fits into a talk message.
pub const MAX_LEN: usize = 255;

pub const BACKSPACE: u8 = 8;
pub const DELETE: u8 = 127;

const PAPER: u8 = 59;
/// Names before `(` and before `[`.
const CALLED: u8 = 221;
const INDEXED: u8 = 157;
const NAME: u8 = token_color(Token::Identifier);

const fn token_color(token: Token) -> u8 {
    match token {
        Token::Space => 231,
        Token::Quote => 216,
        Token::Escape => 214,
        Token::Text => 223,
        Token::Number => 86,
        Token::Error => 203,
        Token::Operator => 219,
        Token::Identifier => 195,
        Token::Keyword => 117,
        Token::Comment => 145,
        Token::Round => 227,
        Token::Square => 120,
        Token::Curly => 87,
        Token::Template => 176,
    }
}

/// One text without the `\` that marks it: a script to run, or something to say.
/// `\\` at the start is said with both.
pub fn script(text: &[u8]) -> Option<&[u8]> {
    match text {
        [b'\\', rest @ ..] if !rest.is_empty() && rest[0] != b'\\' => Some(rest),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TalkBox {
    text: Vec<u8>,
    cursor: usize,
    size: [i32; 2],
    /// Column and line of the cursor. A `\` at the start is in column -1.
    cursor_xy: [i32; 2],
}

impl Default for TalkBox {
    fn default() -> Self {
        Self::new(b"")
    }
}

/// How a text is broken into lines.
struct Flow {
    size: [i32; 2],
    /// Column and line of the cursor.
    cursor_xy: [i32; 2],
    /// The last position in the wanted line that is not behind the wanted column, and
    /// its column.
    found: Option<(usize, i32)>,
}

impl TalkBox {
    /// A finished text, or one to edit, with the cursor at its end. More lines than
    /// [`MAX_LINES`] are not shown.
    pub fn new(text: &[u8]) -> Self {
        let mut talk = Self {
            text: text.to_vec(),
            cursor: text.len(),
            size: [0; 2],
            cursor_xy: [0; 2],
        };
        talk.update();
        talk.size[1] = talk.size[1].min(MAX_LINES);
        talk
    }

    pub fn text(&self) -> &[u8] {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn cursor_xy(&self) -> [i32; 2] {
        self.cursor_xy
    }

    /// Columns and lines of the text, without the frame.
    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    /// Type a character, [`BACKSPACE`] or [`DELETE`]. Returns whether it changed
    /// something: what does not fit is refused.
    pub fn input(&mut self, c: u8) -> bool {
        let before = self.clone();
        match c {
            DELETE if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            BACKSPACE if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            DELETE | BACKSPACE => return false,
            _ if self.text.len() < MAX_LEN => {
                self.text.insert(self.cursor, c);
                self.cursor += 1;
            }
            _ => return false,
        }
        self.update();
        // Even less text can need more lines, if it joins two words.
        let fits = self.size[1] <= MAX_LINES;
        if !fits {
            *self = before;
        }
        fits
    }

    pub fn move_cursor(&mut self, cursor: Cursor) {
        let [x, y] = self.cursor_xy;
        match cursor {
            Cursor::Left if self.cursor > 0 => self.cursor -= 1,
            Cursor::Right if self.cursor < self.text.len() => self.cursor += 1,
            Cursor::TextStart => self.cursor = 0,
            Cursor::TextEnd => self.cursor = self.text.len(),
            Cursor::LineStart => return self.move_to(0, y),
            Cursor::LineEnd => return self.move_to(MAX_WIDTH, y),
            Cursor::Up if y > 0 => return self.move_to(x.max(0), y - 1),
            Cursor::Down if y < self.size[1] - 1 => return self.move_to(x.max(0), y + 1),
            _ => return,
        }
        self.update();
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let flow = self.flow([x, y], |_, _, _, _| {});
        if let Some((cursor, x)) = flow.found {
            self.cursor = cursor;
            self.cursor_xy = [x, y];
        }
    }

    fn update(&mut self) {
        let flow = self.flow([0; 2], |_, _, _, _| {});
        (self.size, self.cursor_xy) = (flow.size, flow.cursor_xy);
    }

    /// Break the text into lines. `print` gets every piece with its column and line and
    /// whether it was put in: a newline that is not part of the text.
    fn flow(&self, wanted: [i32; 2], mut print: impl FnMut(i32, i32, &[u8], bool)) -> Flow {
        let text = &self.text[..];
        let [wanted_x, wanted_y] = wanted;
        let (mut x, mut y) = (0, 0);
        // Length of the word that ends here.
        let mut word = 0;
        if text.first() == Some(&b'\\') {
            (x, word) = (-1, -1);
        }
        let mut width = 2;
        let mut cursor_xy = [0; 2];
        let mut found = None;
        let word_at = |end: usize, word: i32| &text[(end as i32 - word) as usize..];

        let mut i = 0;
        while i < text.len() {
            if i == self.cursor {
                cursor_xy = [x, y];
            }
            if y == wanted_y && x <= wanted_x {
                found = Some((i, x));
            }
            match text[i] {
                b' ' => {
                    print(x - word, y, &word_at(i, word)[..word as usize + 1], false);
                    word = 0;
                    x += 1;
                    width = width.max(x);
                    if x == MAX_WIDTH {
                        print(x, y, b"\n", true);
                        (x, y) = (0, y + 1);
                    }
                }
                b'\n' => {
                    print(x - word, y, &word_at(i, word)[..word as usize + 1], false);
                    width = width.max(x + 1);
                    word = 0;
                    (x, y) = (0, y + 1);
                }
                _ if x == MAX_WIDTH - 1 => {
                    // The word goes to the next line, or it is broken if it is alone.
                    let is_alone = x == word;
                    let (end, end_x) = match is_alone {
                        true => (i - 1, x - 1),
                        false => (i - word as usize - 1, x - word - 1),
                    };
                    if y == wanted_y && end_x <= wanted_x {
                        found = Some((end, end_x));
                    }
                    if is_alone {
                        width = MAX_WIDTH;
                        print(0, y, &word_at(i, word)[..word as usize], false);
                        print(x, y, b"\n", true);
                    } else {
                        print(x - word, y, b"\n", true);
                        i -= word as usize;
                    }
                    word = 0;
                    (x, y) = (0, y + 1);
                    continue;
                }
                _ => {
                    x += 1;
                    word += 1;
                }
            }
            i += 1;
        }
        print(x - word, y, word_at(text.len(), word), false);
        print(x, y, b"\n", true);
        if self.cursor == text.len() {
            cursor_xy = [x, y];
        }
        if y == wanted_y && x <= wanted_x {
            found = Some((text.len(), x));
        }
        Flow {
            size: [width.max(x + 1), y + 1],
            cursor_xy,
            found,
        }
    }

    /// Columns to the left and right of the tail that the frame covers.
    fn columns(&self, x: i32) -> [i32; 2] {
        let width = self.size[0] + 3;
        let left = x - width / 2;
        [left, left + width - 1]
    }

    /// The cells it covers when drawn at a position, as x, y, width and height: the
    /// frame and the tail.
    pub fn areas(&self, x: i32, y: i32) -> [[i32; 4]; 2] {
        let [left, right] = self.columns(x);
        [
            [left, y + 1, right - left + 1, self.size[1] + 4],
            [x, y, 1, 1],
        ]
    }

    /// Draw it. The position is the end of the tail.
    pub fn paint(&self, cells: &mut UiCells, x: i32, y: i32, cursor: bool, name: Option<&[u8]>) {
        let [left, right] = self.columns(x);
        let lower = y + 1;
        let upper = y + 4 + self.size[1];
        // Behind the last column of the text.
        let end = left + 2 + self.size[0];
        let mut put = |x, y, gl, fg| cells.put(x, y, gl, fg, color::BLACK);

        put(left, lower, 192, color::LT_GREY);
        put(right, lower, 217, color::LT_GREY);
        put(left, upper, 218, color::LT_GREY);
        put(right, upper, 191, color::LT_GREY);
        for x in left + 1..right {
            put(x, lower, 196, color::LT_GREY);
            match name.and_then(|name| name.get((x - left - 1) as usize)) {
                Some(&c) => put(x, upper, c, color::WHITE),
                None => put(x, upper, 196, color::LT_GREY),
            }
        }
        for y in lower + 1..upper {
            put(left, y, 179, color::LT_GREY);
            put(right, y, 179, color::LT_GREY);
        }
        put(x, y, 179, color::LT_GREY);
        put(x, lower, 194, color::LT_GREY);
        let paper = AnsiCell {
            fg: color::BLACK,
            bk: PAPER,
            gl: b' ',
            spare: 0,
        };
        cells.fill_rect(
            left + 1,
            lower + 1,
            end - left - 1,
            upper - lower - 1,
            paper,
        );

        self.paint_text(cells, left + 2, upper - 2, end);

        if self.text.first() == Some(&b'\\')
            && let Some(cell) = cells.cell_mut(left + 1, upper - 2)
        {
            (cell.gl, cell.fg) = (b'\\', color::DK_RED);
        }
        let [column, line] = self.cursor_xy;
        if cursor && let Some(cell) = cells.cell_mut(left + 2 + column, upper - 2 - line) {
            std::mem::swap(&mut cell.fg, &mut cell.bk);
        }
    }

    /// Draw the lines from `top` downwards, each up to the column `end`.
    fn paint_text(&self, cells: &mut UiCells, left: i32, top: i32, end: i32) {
        let is_script = self.text.first() == Some(&b'\\') && self.text.get(1) != Some(&b'\\');
        let mut lexer = Lexer::default();
        // Where the characters of the script are, for colors that come later.
        let mut drawn: Vec<[i32; 2]> = Vec::new();
        self.flow([0; 2], |column, line, piece, put_in| {
            let y = top - line;
            if line >= self.size[1] || !(0..cells.height()).contains(&y) {
                return;
            }
            let mut fg = color::WHITE;
            let mut put = |x, c: u8| {
                if is_script && !put_in {
                    let (token, back) = lexer.next(c);
                    fg = token_color(token);
                    let name_color = match token {
                        Token::Round => Some(CALLED),
                        Token::Square => Some(INDEXED),
                        _ => None,
                    };
                    for &[x, y] in drawn.iter().rev().take(back) {
                        if let Some(cell) = cells.cell_mut(x, y)
                            && (name_color.is_none() || cell.fg == NAME)
                        {
                            cell.fg = name_color.unwrap_or(fg);
                        }
                    }
                    drawn.push([x, y]);
                }
                let gl = if c == b'\n' { b' ' } else { c };
                cells.put(x, y, gl, fg, PAPER);
            };
            for (x, &c) in (left + column..).zip(piece) {
                if c == b'\n' {
                    // It fills the rest of the line.
                    (x..end).for_each(|x| put(x, c));
                } else {
                    put(x, c);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_never_makes_an_eighth_line() {
        // Without the last space there is one word that needs two lines of its own.
        let text = [&[b'\n'; 5][..], b"zz ", &[b'a'; 14], b" ", &[b'b'; 25]].concat();
        let mut talk = TalkBox::new(&text);
        assert_eq!(talk.size()[1], 7);
        (0..25).for_each(|_| talk.move_cursor(Cursor::Left));
        let before = talk.clone();
        assert!(!talk.input(BACKSPACE));
        assert_eq!(talk, before);
    }

    #[test]
    fn a_text_is_as_long_as_a_message_can_be() {
        let mut talk = TalkBox::new(&[b' '; MAX_LEN]);
        assert!(!talk.input(b'x'));
    }

    #[test]
    fn long_speech_is_cut_after_seven_lines() {
        let talk = TalkBox::new(b"1\n2\n3\n4\n5\n6\n7\n8\n9");
        assert_eq!(talk.size(), [2, 7]);
        let mut cells = UiCells::from_cells(20, vec![AnsiCell::default(); 400]);
        talk.paint(&mut cells, 10, 2, false, None);
        let glyphs: Vec<u8> = cells.cells().iter().map(|cell| cell.gl).collect();
        assert!(glyphs.contains(&b'7') && !glyphs.contains(&b'8'));
    }

    #[test]
    fn one_backslash_starts_a_script() {
        assert_eq!(script(b"\\ak.x()"), Some(&b"ak.x()"[..]));
        assert_eq!(script(b"\\\\hello"), None);
        assert_eq!(script(b"\\"), None);
        assert_eq!(script(b"hello"), None);
    }
}
