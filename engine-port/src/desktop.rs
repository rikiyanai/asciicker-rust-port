//! The game as a program.

use std::io::IsTerminal;
use std::process::ExitCode;

use asciicker_engine::app::add_game;
use asciicker_engine::cli::{self, Command, Invocation, LaunchOptions};
use asciicker_engine::commands;
use asciicker_engine::observe::ObservePlugin;
use asciicker_engine::render::parallel::task_pools;
use asciicker_engine::session::hosting;
use asciicker_engine::terminal::{HeadlessPlugins, TerminalPlugin, terminal_cells};
use asciicker_engine::web_pack;
use asciicker_engine::window::{GridWindowPlugin, primary_window};
use bevy::app::AppExit;
use bevy::asset::UnapprovedPathMode;
use bevy::prelude::*;

pub fn main() -> ExitCode {
    let invocation = cli::parse(std::env::args().skip(1), |name| std::env::var(name).ok());
    let mut options = match invocation {
        Ok(Invocation::Run(options)) => *options,
        Ok(Invocation::Help) => {
            print!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(Invocation::Version) => {
            let commit = env!("ASCIICKER_GIT_HASH");
            println!("asciicker {} ({commit})", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("asciicker: {error}");
            return ExitCode::from(2);
        }
    };
    let result = match options.command {
        Command::Menu | Command::Play | Command::Join | Command::Host => play(options),
        Command::Numabe => commands::choose_numabe(&mut options).and_then(|()| play(options)),
        Command::Server => hosting::run(&options).map(|()| AppExit::Success),
        Command::Editor => commands::run_editor().map(|()| AppExit::Success),
        Command::Launcher => commands::run_launcher()
            .map(|()| AppExit::Success)
            .map_err(|error| error.to_string()),
        Command::WebPack => {
            let folder = options.web.unwrap_or_default();
            web_pack::write_packs(&folder, &options.packed_maps).map(|report| {
                print!("{report}");
                AppExit::Success
            })
        }
        Command::EditorPack => {
            let folder = options.web.unwrap_or_default();
            web_pack::write_editor_pack(&folder).map(|()| AppExit::Success)
        }
        Command::Check => commands::check().map(|report| {
            println!("{report}");
            AppExit::Success
        }),
    };
    match result {
        Ok(AppExit::Success) => ExitCode::SUCCESS,
        Ok(AppExit::Error(code)) => ExitCode::from(code.get()),
        Err(error) => {
            eprintln!("asciicker: {error}");
            ExitCode::FAILURE
        }
    }
}

fn play(options: LaunchOptions) -> Result<AppExit, String> {
    if let Err(error) = commands::check_assets() {
        if options.observe.is_none() && !options.terminal && std::io::stderr().is_terminal() {
            show_error(&error);
        }
        return Err(error);
    }

    let mut app = App::new();
    let assets = AssetPlugin {
        // Maps may lie anywhere.
        unapproved_path_mode: UnapprovedPathMode::Allow,
        ..default()
    };
    if options.observe.is_some() {
        app.add_plugins(HeadlessPlugins {
            window: options.window_size,
            assets,
        });
    } else if options.terminal {
        let window = terminal_cells().map_err(|error| format!("not in a terminal: {error}"))?;
        app.add_plugins(HeadlessPlugins { window, assets });
    } else {
        let window = WindowPlugin {
            primary_window: Some(primary_window(&options)),
            ..default()
        };
        app.add_plugins(DefaultPlugins.set(window).set(assets).set(task_pools()));
    }

    let is_observed = options.observe.is_some();
    let is_in_terminal = options.terminal;
    add_game(&mut app, options);
    if is_observed {
        app.add_plugins(ObservePlugin);
    } else if is_in_terminal {
        app.add_plugins(TerminalPlugin);
    } else {
        app.add_plugins(GridWindowPlugin);
    }

    #[cfg(feature = "schedule_dump")]
    app.add_plugins(bevy_mod_debugdump::CommandLineArgs);

    Ok(app.run())
}

/// The console of a game that was started from the desktop closes with it.
#[cfg(windows)]
fn show_error(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows_sys::w;

    let text: Vec<u16> = error.encode_utf16().chain([0]).collect();
    // SAFETY: both texts end with zero and live until the function returns.
    unsafe { MessageBoxW(0, text.as_ptr(), w!("Asciicker"), MB_OK | MB_ICONERROR) };
}

#[cfg(not(windows))]
fn show_error(_: &str) {}
