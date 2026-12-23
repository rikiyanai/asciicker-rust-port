//! The terminal: its size, its keys, a clock and the output.

use std::io::{self, IsTerminal, Write};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

pub const CLEAR: &str = "\x1b[H\x1b[2J";
pub const OPEN_SCREEN: &str = "\x1b[?1049h\x1b[?25l";
pub const CLOSE_SCREEN: &str = "\x1b[?1049l\x1b[?25h\x1b[0m";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Escape,
    Enter,
    Backspace,
    /// Ctrl+S or Ctrl+W
    Save,
    /// Ctrl+C
    Interrupt,
    /// The window has another size; draw again.
    Resized,
}

pub trait Terminal {
    /// Columns and rows.
    fn size(&self) -> (usize, usize);
    /// Time since some fixed moment.
    fn now(&self) -> Duration;
    /// The next key; `None` when none came within `wait`. Without `wait` it waits for ever.
    fn key(&mut self, wait: Option<Duration>) -> io::Result<Option<Key>>;
    fn write(&mut self, text: &str) -> io::Result<()>;
}

/// The size of the window: COLUMNS and LINES, then the terminal, then `fallback`.
pub fn window_size(fallback: (usize, usize)) -> (usize, usize) {
    let variable = |name| {
        let value: Option<usize> = std::env::var(name).ok()?.trim().parse().ok();
        value.filter(|&size| size > 0)
    };
    let terminal = io::stdout()
        .is_terminal()
        .then(crossterm::terminal::size)
        .and_then(io::Result::ok);
    let part = |name, size: Option<u16>, fallback| {
        variable(name)
            .or(size.map(usize::from).filter(|&size| size > 0))
            .unwrap_or(fallback)
    };
    (
        part("COLUMNS", terminal.map(|size| size.0), fallback.0),
        part("LINES", terminal.map(|size| size.1), fallback.1),
    )
}

/// Writes a text to standard output, with colours if that is a terminal.
pub fn print(text: &str) -> io::Result<()> {
    #[cfg(windows)]
    crossterm::ansi_support::supports_ansi();
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// The real terminal, reading single keys until it is dropped.
pub struct Console {
    start: Instant,
    fallback: (usize, usize),
}

impl Console {
    pub fn open(fallback: (usize, usize)) -> io::Result<Self> {
        #[cfg(windows)]
        crossterm::ansi_support::supports_ansi();
        enable_raw_mode()?;
        Ok(Self {
            start: Instant::now(),
            fallback,
        })
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

impl Terminal for Console {
    fn size(&self) -> (usize, usize) {
        window_size(self.fallback)
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn key(&mut self, wait: Option<Duration>) -> io::Result<Option<Key>> {
        let end = wait.map(|wait| Instant::now() + wait);
        loop {
            if let Some(end) = end
                && !event::poll(end.saturating_duration_since(Instant::now()))?
            {
                return Ok(None);
            }
            match event::read()? {
                Event::Resize(..) => return Ok(Some(Key::Resized)),
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if let Some(key) = translate(key.code, key.modifiers) {
                        return Ok(Some(key));
                    }
                }
                _ => {}
            }
        }
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        // In raw mode a line feed does not return to the first column.
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())?;
        out.flush()
    }
}

fn translate(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    // AltGr arrives as Ctrl+Alt and types characters such as [ and {.
    let control =
        modifiers.contains(KeyModifiers::CONTROL) && !modifiers.contains(KeyModifiers::ALT);
    Some(match code {
        KeyCode::Char(c) if control => match c.to_ascii_lowercase() {
            'c' => Key::Interrupt,
            's' | 'w' => Key::Save,
            _ => return None,
        },
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Esc => Key::Escape,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}
