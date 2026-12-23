//! Text with colours: widths, boxes and the notation of Python values.

use std::fmt::Write as _;

use serde_json::Value;

use crate::sheet::Rgb;

pub const RESET: &str = "\x1b[0m";

/// Code page 437, as Unicode. 0 and 255 are blank.
const CP437: &str = concat!(
    " ☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼",
    " !\"#$%&'()*+,-./0123456789:;<=>?",
    "@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_",
    "`abcdefghijklmnopqrstuvwxyz{|}~⌂",
    "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒ",
    "áíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐",
    "└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀",
    "αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}",
);

/// The character of a glyph; only the low byte counts.
pub fn cp437(glyph: u32) -> char {
    CP437.chars().nth((glyph & 0xff) as usize).unwrap_or(' ')
}

pub fn fg(color: Rgb) -> String {
    format!("\x1b[38;2;{};{};{}m", color[0], color[1], color[2])
}

pub fn bg(color: Rgb) -> String {
    format!("\x1b[48;2;{};{};{}m", color[0], color[1], color[2])
}

/// The text without colour and other control sequences (`ESC [ ... letter`).
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("\x1b[") {
        out.push_str(&rest[..start]);
        let sequence = &rest[start + 2..];
        let end = sequence
            .find(|c: char| !matches!(c, ' '..='?'))
            .unwrap_or(sequence.len());
        match sequence[end..].chars().next() {
            Some(last @ '@'..='~') => rest = &sequence[end + last.len_utf8()..],
            _ => {
                out.push_str("\x1b[");
                rest = sequence;
            }
        }
    }
    out + rest
}

/// How many columns the text takes.
pub fn width(text: &str) -> usize {
    let mut count = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Every sequence in the screens is `ESC [ digits ; ... letter`.
            chars.by_ref().skip(1).find(|c| c.is_ascii_alphabetic());
        } else {
            count += 1;
        }
    }
    count
}

pub fn widest(lines: &[String]) -> usize {
    lines.iter().map(|line| width(line)).max().unwrap_or(0)
}

/// The text with blanks up to `columns`.
pub fn pad(text: &str, columns: usize) -> String {
    let missing = columns.saturating_sub(width(text));
    format!("{text}{}", " ".repeat(missing))
}

/// Puts blocks of lines side by side.
pub fn columns(blocks: &[&[String]], gap: usize) -> Vec<String> {
    let widths: Vec<usize> = blocks.iter().map(|block| widest(block)).collect();
    let height = blocks.iter().map(|block| block.len()).max().unwrap_or(0);
    (0..height)
        .map(|row| {
            let mut line = String::new();
            for (index, block) in blocks.iter().enumerate() {
                if index > 0 {
                    line.push_str(&" ".repeat(gap));
                }
                line.push_str(&pad(block.get(row).map_or("", |text| text), widths[index]));
            }
            line.truncate(line.trim_end().len());
            line
        })
        .collect()
}

/// A number with commas between the thousands.
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A text as Python shows it in a list: quoted, with escapes.
pub fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() || c == '\u{a0}' => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// A JSON value as Python prints it.
pub fn python(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => quoted(text),
        Value::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(python).collect::<Vec<_>>().join(", ")
            )
        }
        Value::Object(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(key, value)| format!("{}: {}", quoted(key), python(value)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
    }
}

/// The value itself for a text, otherwise as [`python`].
pub fn python_text(value: &Value) -> String {
    value.as_str().map_or_else(|| python(value), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_page_has_256_characters() {
        assert_eq!(CP437.chars().count(), 256);
        assert_eq!(cp437(7), '•');
        assert_eq!(cp437(127), '⌂');
        assert_eq!(cp437(0xdb), '█');
        assert_eq!(cp437(0x1_41), 'A');
    }

    #[test]
    fn width_ignores_colours() {
        let text = format!("{}ab{RESET}·", fg([1, 2, 3]));
        assert_eq!(width(&text), 3);
        assert_eq!(plain(&text), "ab·");
        assert_eq!(pad(&text, 5), format!("{text}  "));
        assert_eq!(plain("a\x1b[é"), "a\x1b[é");
    }

    #[test]
    fn python_notation() {
        assert_eq!(quoted("it's"), "\"it's\"");
        assert_eq!(quoted("a'b\"\n"), "'a\\'b\"\\n'");
        assert_eq!(thousands(6_807_104), "6,807,104");
        let value = serde_json::json!({"cell_delta": 0, "key": "x", "list": [null, true]});
        assert_eq!(
            python(&value),
            "{'cell_delta': 0, 'key': 'x', 'list': [None, True]}"
        );
    }
}
