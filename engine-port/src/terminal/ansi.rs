//! The grid of cells as text with escape sequences, as `Print` of the runtime writes it.

use std::io::Write;

use crate::output::ascii_cell_grid::AsciiCellGrid;

/// CP437 as Unicode. Zero and 255 are blank.
#[rustfmt::skip]
pub const CP437: [&str; 256] = [
    " ", "☺", "☻", "♥", "♦", "♣", "♠", "•", "◘", "○", "◙", "♂", "♀", "♪", "♫", "☼",
    "►", "◄", "↕", "‼", "¶", "§", "▬", "↨", "↑", "↓", "→", "←", "∟", "↔", "▲", "▼",
    " ", "!", "\"", "#", "$", "%", "&", "'", "(", ")", "*", "+", ",", "-", ".", "/",
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", ":", ";", "<", "=", ">", "?",
    "@", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O",
    "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "[", "\\", "]", "^", "_",
    "`", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o",
    "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", "{", "|", "}", "~", "⌂",
    "Ç", "ü", "é", "â", "ä", "à", "å", "ç", "ê", "ë", "è", "ï", "î", "ì", "Ä", "Å",
    "É", "æ", "Æ", "ô", "ö", "ò", "û", "ù", "ÿ", "Ö", "Ü", "¢", "£", "¥", "₧", "ƒ",
    "á", "í", "ó", "ú", "ñ", "Ñ", "ª", "º", "¿", "⌐", "¬", "½", "¼", "¡", "«", "»",
    "░", "▒", "▓", "│", "┤", "╡", "╢", "╖", "╕", "╣", "║", "╗", "╝", "╜", "╛", "┐",
    "└", "┴", "┬", "├", "─", "┼", "╞", "╟", "╚", "╔", "╩", "╦", "╠", "═", "╬", "╧",
    "╨", "╤", "╥", "╙", "╘", "╒", "╓", "╫", "╪", "┘", "┌", "█", "▄", "▌", "▐", "▀",
    "α", "ß", "Γ", "π", "Σ", "σ", "µ", "τ", "Φ", "Θ", "Ω", "δ", "∞", "φ", "ε", "∩",
    "≡", "±", "≥", "≤", "⌠", "⌡", "÷", "≈", "°", "∙", "·", "√", "ⁿ", "²", "■", " ",
];

/// The colour of the 6x6x6 cube of xterm that the runtime rounds to.
pub fn palette_index([red, green, blue, _]: [u8; 4]) -> u8 {
    let level = |channel: u8| (channel as u16 + 25) / 51;
    (16 + 36 * level(red) + 6 * level(green) + level(blue)) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// Selects palette entries.
    Xterm256,
    /// The Linux console has 16 colours. Two of them are redefined for every change.
    LinuxConsole,
}

/// Append the whole grid. `line_end` separates rows: a terminal in raw mode needs `\r\n`.
pub fn print(grid: &AsciiCellGrid, colors: Colors, line_end: &str, out: &mut Vec<u8>) {
    out.extend(b"\x1b[H");
    if colors == Colors::LinuxConsole {
        out.extend(b"\x1b[30;41;25m");
    }
    let mut shown: [Option<u8>; 2] = [None, None];
    for y in (0..grid.height).rev() {
        for x in 0..grid.width {
            let (glyph, fg, bg) = grid.cell_at(x, y);
            let wanted = [palette_index(fg), palette_index(bg)];
            let changes = [0, 1].map(|i| shown[i] != Some(wanted[i]));
            match colors {
                Colors::Xterm256 => select_colors(wanted, changes, out),
                Colors::LinuxConsole => redefine_colors(wanted, changes, out),
            }
            shown = wanted.map(Some);
            out.extend(CP437.get(glyph as usize).unwrap_or(&"?").as_bytes());
        }
        if y > 0 {
            out.extend(line_end.as_bytes());
        }
    }
}

fn select_colors([fg, bg]: [u8; 2], changes: [bool; 2], out: &mut Vec<u8>) {
    match changes {
        [true, true] => write!(out, "\x1b[38;5;{fg};48;5;{bg}m"),
        [true, false] => write!(out, "\x1b[38;5;{fg}m"),
        [false, true] => write!(out, "\x1b[48;5;{bg}m"),
        [false, false] => Ok(()),
    }
    .expect("vectors accept everything");
}

fn redefine_colors(wanted: [u8; 2], changes: [bool; 2], out: &mut Vec<u8>) {
    for entry in 0..2 {
        if changes[entry] {
            let color = wanted[entry] - 16;
            let [red, green, blue] = [color / 36, color / 6 % 6, color % 6].map(|c| c * 51);
            write!(out, "\x1b]P{entry}{red:02x}{green:02x}{blue:02x}")
                .expect("vectors accept everything");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_to_the_nearest_level() {
        assert_eq!(palette_index([0, 0, 0, 255]), 16);
        assert_eq!(palette_index([255, 255, 255, 255]), 231);
        assert_eq!(palette_index([51, 102, 153, 255]), 16 + 36 + 12 + 3);
        assert_eq!(palette_index([25, 26, 77, 255]), 16 + 6 + 2);
    }

    #[test]
    fn unknown_glyphs_leave_the_columns_intact() {
        let mut grid = AsciiCellGrid::new(2, 1);
        grid.char_indices = vec![600, 65];
        let mut out = Vec::new();
        print(&grid, Colors::Xterm256, "\r\n", &mut out);
        assert_eq!(out, b"\x1b[H\x1b[38;5;16;48;5;16m?A");
    }
}
