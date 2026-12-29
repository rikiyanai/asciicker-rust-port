//! Plays the game in a text terminal instead of a window.

pub mod ansi;
pub mod input;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use bevy::app::TerminalCtrlCHandlerPlugin;
use bevy::app::{AppExit, PanicHandlerPlugin, PluginGroupBuilder, ScheduleRunnerPlugin};
use bevy::diagnostic::{DiagnosticsPlugin, FrameCountPlugin};
use bevy::gilrs::GilrsPlugin;
use bevy::input::{InputPlugin, InputSystems};
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::time::TimePlugin;
use bevy::window::{ExitCondition, PrimaryWindow, WindowEvent, WindowResized, WindowResolution};
use crossterm::event::{
    DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::{event, execute, queue};

use crate::files::{FilesPlugin, base_path};
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::camera::camera_update_system;
use crate::render::config::RenderConfig;
use crate::render::parallel::task_pools;
use crate::window::{CellLayout, DisplayCommand, resize_grid};
use ansi::Colors;
use input::{TerminalInput, Translator};

/// Larger terminals are filled only in part, as by the runtime.
const MAX_CELLS: [u16; 2] = [160, 90];
const FRAME: Duration = Duration::from_micros(16_667);

/// Pixels per side of the fonts for the Linux console.
const CONSOLE_FONTS: [u32; 11] = [6, 8, 10, 12, 14, 16, 18, 20, 24, 28, 32];
const FIRST_CONSOLE_FONT: usize = 4;

/// What Bevy's `DefaultPlugins` contain that needs neither a screen nor a GPU, with a
/// window of the given size that exists only for the game.
pub struct HeadlessPlugins {
    pub window: [u32; 2],
    pub assets: AssetPlugin,
}

impl PluginGroup for HeadlessPlugins {
    fn build(self) -> PluginGroupBuilder {
        let [width, height] = self.window;
        PluginGroupBuilder::start::<Self>()
            .add(PanicHandlerPlugin)
            .add(task_pools())
            .add(FrameCountPlugin)
            .add(TimePlugin)
            .add(ScheduleRunnerPlugin::run_loop(FRAME))
            .add(TransformPlugin)
            .add(DiagnosticsPlugin)
            .add(InputPlugin)
            .add(WindowPlugin {
                primary_window: Some(Window {
                    resolution: WindowResolution::new(width, height)
                        .with_scale_factor_override(1.0),
                    ..default()
                }),
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .add(TerminalCtrlCHandlerPlugin)
            .add(FilesPlugin)
            .add(self.assets)
            .add(ImagePlugin::default_nearest())
            .add(GilrsPlugin)
            .add(StatesPlugin)
    }
}

/// The number of cells of a terminal that the game uses.
fn used_cells([columns, rows]: [u16; 2]) -> [u32; 2] {
    [
        columns.min(MAX_CELLS[0]).max(1),
        rows.min(MAX_CELLS[1]).max(1),
    ]
    .map(u32::from)
}

/// The cells of the terminal that the program was started in.
pub fn terminal_cells() -> io::Result<[u32; 2]> {
    let (columns, rows) = crossterm::terminal::size()?;
    Ok(used_cells([columns, rows]))
}

/// Shows [`AsciiCellGrid`] in the terminal and reads its keys and mouse.
pub struct TerminalPlugin;

impl Plugin for TerminalPlugin {
    fn build(&self, app: &mut App) {
        let screen = Screen::open().unwrap_or_else(|error| {
            restore();
            panic!("this terminal cannot show the game: {error}")
        });
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            restore();
            previous_hook(panic);
        }));
        app.insert_resource(screen)
            .insert_resource(CellLayout::new(1, [1, 1]))
            .add_systems(Startup, listen)
            .add_systems(PreUpdate, read_terminal.before(InputSystems))
            .add_systems(
                Update,
                (
                    fit_grid_to_terminal.before(camera_update_system),
                    obey_display_commands,
                ),
            )
            .add_systems(Last, show);
    }
}

#[derive(Resource)]
struct Screen {
    colors: Colors,
    has_releases: bool,
    is_fullscreen: bool,
    console_font: Option<ConsoleFont>,
    /// The last picture, not to send it again.
    shown: Vec<u8>,
}

impl Screen {
    fn open() -> io::Result<Self> {
        // The virtual consoles of Linux know no 256 colours but let programs load a font.
        let is_console = std::env::var("TERM").is_ok_and(|term| term == "linux");
        let console_font = if is_console {
            ConsoleFont::load()
        } else {
            None
        };
        crossterm::terminal::enable_raw_mode()?;
        // On Windows the keyboard is read as events, which include releases.
        let is_kitty =
            !cfg!(windows) && crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
        let mut out = io::stdout();
        // Second screen, no line wrap, no cursor.
        execute!(out, EnableMouseCapture, EnableFocusChange)?;
        out.write_all(b"\x1b[?1049h\x1b[H\x1b[2J\x1b[?7l\x1b[?25l")?;
        if is_kitty {
            execute!(
                out,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                        | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
                )
            )?;
        }
        out.flush()?;
        Ok(Self {
            colors: if is_console {
                Colors::LinuxConsole
            } else {
                Colors::Xterm256
            },
            has_releases: cfg!(windows) || is_kitty,
            is_fullscreen: false,
            console_font,
            shown: Vec::new(),
        })
    }

    fn zoom(&mut self, step: i32) -> io::Result<()> {
        if let Some(font) = &mut self.console_font {
            font.step(step);
            return Ok(());
        }
        // Only xterm knows this, if it allows font operations.
        let sign = if step > 0 { '+' } else { '-' };
        write!(io::stdout(), "\x1b]50;#{sign}1\x07")?;
        self.set_fullscreen(self.is_fullscreen)
    }

    fn set_fullscreen(&mut self, is_fullscreen: bool) -> io::Result<()> {
        self.is_fullscreen = is_fullscreen;
        write!(io::stdout(), "\x1b[9;{}t", is_fullscreen as u8)?;
        io::stdout().flush()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        restore();
        if self.colors == Colors::LinuxConsole {
            // Its own palette, and a clean last line.
            let (_, rows) = crossterm::terminal::size().unwrap_or((80, 25));
            print!("\x1b[{rows};1f\x1b]R\x1b[2K");
        }
    }
}

/// Give the terminal back as it was. Errors do not matter any more.
fn restore() {
    let mut out = io::stdout();
    // Terminals without these modes ignore the sequences.
    if !cfg!(windows) {
        let _ = queue!(out, PopKeyboardEnhancementFlags);
    }
    let _ = queue!(out, DisableFocusChange, DisableMouseCapture);
    let _ = out.write_all(b"\x1b[39m\x1b[49m\x1b[?1049l\x1b[?7h\x1b[?25h");
    let _ = out.flush();
    let _ = crossterm::terminal::disable_raw_mode();
}

/// A font set with `setfont`. The one from before returns at the end.
struct ConsoleFont {
    index: usize,
    previous: PathBuf,
}

impl ConsoleFont {
    /// `None` outside of a virtual console or without `setfont`.
    fn load() -> Option<Self> {
        let terminal = std::fs::read_link("/proc/self/fd/0").ok()?;
        let number = terminal.to_str()?.strip_prefix("/dev/tty")?.parse::<u8>();
        let previous = std::env::temp_dir().join(format!("asciicker.{}.psf", number.ok()?));
        let saved = Command::new("setfont").arg("-O").arg(&previous).status();
        saved.ok().filter(|status| status.success())?;
        let font = Self {
            index: FIRST_CONSOLE_FONT,
            previous,
        };
        font.set();
        Some(font)
    }

    fn step(&mut self, step: i32) {
        self.index = (self.index as i32 + step).clamp(0, CONSOLE_FONTS.len() as i32 - 1) as usize;
        self.set();
    }

    fn set(&self) {
        let size = CONSOLE_FONTS[self.index];
        let font = format!("assets/fonts/cp437_{size}x{size}.png.psf");
        let _ = Command::new("setfont").arg(base_path().join(font)).status();
    }
}

impl Drop for ConsoleFont {
    fn drop(&mut self) {
        let _ = Command::new("setfont").arg(&self.previous).status();
        let _ = std::fs::remove_file(&self.previous);
    }
}

#[derive(Resource)]
struct Listener(Translator);

fn listen(
    window: Single<Entity, With<PrimaryWindow>>,
    screen: Res<Screen>,
    mut commands: Commands,
) {
    commands.insert_resource(Listener(Translator::new(*window, screen.has_releases)));
}

/// Like winit, every message also becomes a [`WindowEvent`], which keeps their order.
#[allow(clippy::too_many_arguments)]
fn read_terminal(
    mut listener: ResMut<Listener>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut screen: ResMut<Screen>,
    mut keys: MessageWriter<bevy::input::keyboard::KeyboardInput>,
    mut buttons: MessageWriter<bevy::input::mouse::MouseButtonInput>,
    mut moves: MessageWriter<CursorMoved>,
    mut wheel: MessageWriter<bevy::input::mouse::MouseWheel>,
    mut events: MessageWriter<WindowEvent>,
    mut exit: MessageWriter<AppExit>,
) {
    let mut inputs = Vec::new();
    let is_open = (|| {
        while event::poll(Duration::ZERO)? {
            let event = event::read()?;
            listener.0.translate(&event, Instant::now(), &mut inputs);
        }
        io::Result::Ok(())
    })();
    if is_open.is_err() {
        exit.write(AppExit::error());
    }
    listener.0.expire(Instant::now(), &mut inputs);
    for input in inputs {
        match input {
            TerminalInput::Key(input) => {
                events.write(input.clone().into());
                keys.write(input);
            }
            TerminalInput::Button(input) => {
                events.write(input.into());
                buttons.write(input);
            }
            TerminalInput::Moved(input) => {
                window.set_physical_cursor_position(Some(input.position.as_dvec2()));
                events.write(input.clone().into());
                moves.write(input);
            }
            TerminalInput::Wheel(input) => {
                events.write(input.into());
                wheel.write(input);
            }
            TerminalInput::Resized(cells) => {
                let [width, height] = used_cells(cells);
                window.resolution.set_physical_resolution(width, height);
                // Cells outside of the grid stay otherwise.
                let _ = io::stdout().write_all(b"\x1b[39m\x1b[49m\x1b[2J");
                screen.shown.clear();
            }
            TerminalInput::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

fn fit_grid_to_terminal(
    window: Single<(Entity, &Window), With<PrimaryWindow>>,
    mut layout: ResMut<CellLayout>,
    mut render_config: ResMut<RenderConfig>,
    mut grid: ResMut<AsciiCellGrid>,
    mut resized: MessageWriter<WindowResized>,
    mut events: MessageWriter<WindowEvent>,
) {
    let (entity, window) = *window;
    let fitting = CellLayout::new(1, [window.physical_width(), window.physical_height()]);
    if *layout != fitting {
        *layout = fitting;
        let message = WindowResized {
            window: entity,
            width: window.width(),
            height: window.height(),
        };
        events.write(message.clone().into());
        resized.write(message);
    }
    resize_grid(fitting.grid, &mut render_config, &mut grid);
}

fn obey_display_commands(mut commands: MessageReader<DisplayCommand>, mut screen: ResMut<Screen>) {
    for command in commands.read() {
        // A terminal that is gone is noticed when the next picture is shown.
        let _ = match command {
            DisplayCommand::GlyphIn => screen.zoom(1),
            DisplayCommand::GlyphOut => screen.zoom(-1),
            DisplayCommand::ToggleFullscreen => {
                let is_fullscreen = !screen.is_fullscreen;
                screen.set_fullscreen(is_fullscreen)
            }
            DisplayCommand::ZoomIn
            | DisplayCommand::ZoomOut
            | DisplayCommand::TogglePerspective
            | DisplayCommand::Screenshot => Ok(()),
        };
    }
}

fn show(
    grid: Res<AsciiCellGrid>,
    mut screen: ResMut<Screen>,
    mut picture: Local<Vec<u8>>,
    mut exit: MessageWriter<AppExit>,
) {
    picture.clear();
    ansi::print(&grid, screen.colors, "\r\n", &mut picture);
    if *picture == screen.shown {
        return;
    }
    let mut out = io::stdout().lock();
    if out.write_all(&picture).and_then(|()| out.flush()).is_err() {
        exit.write(AppExit::error());
    }
    std::mem::swap(&mut *picture, &mut screen.shown);
}
