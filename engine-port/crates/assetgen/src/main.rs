use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asciicker_assetgen::wizard::{Stop, Wizard, file_dialog};
use clap::Parser;

/// Asks for a picture, a sprite sheet or a Blender scene, and turns it into a sprite sheet of the
/// game (.xp) in the folder "staging".
#[derive(Debug, Parser)]
#[command(name = "asset_generator")]
struct Args {
    /// Wait for the Enter key at the end, for a console that closes with the program
    #[arg(long)]
    wait: bool,
    /// Show the whole object of a Blender scene, not what is within 1.4 units of the origin
    #[arg(long)]
    fit: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut input = io::stdin().lock();
    let mut out = io::stdout();
    let mut wizard = Wizard {
        input: &mut input,
        out: &mut out,
        color: shows_color(),
        staging: PathBuf::from("staging"),
        fit: args.fit,
        browse: file_dialog(),
        open: open_beside,
    };
    let color = wizard.color;
    // Without this the console would show nothing at all.
    let _ = ctrlc::set_handler(move || {
        println!("\n\n{}", yellow("  Interrupted.", color));
        std::process::exit(0);
    });
    let result = wizard.run();
    match &result {
        Ok(()) => {}
        Err(Stop::Closed) => println!("\n\n{}", yellow("  Input closed.", color)),
        Err(error) => eprintln!("{error}"),
    }
    if args.wait && result.is_ok() {
        print!("  Press Enter to close.");
        let _ = out.flush();
        let _ = input.read_line(&mut String::new());
    }
    match result {
        Err(Stop::Console(_)) => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}

fn yellow(text: &str, color: bool) -> String {
    if color {
        format!("\x1b[33m{text}\x1b[0m")
    } else {
        text.into()
    }
}

fn shows_color() -> bool {
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    #[cfg(windows)]
    let supported = crossterm::ansi_support::supports_ansi();
    #[cfg(not(windows))]
    let supported = true;
    supported && set("NO_COLOR").is_empty() && set("TERM") != "dumb" && io::stdout().is_terminal()
}

fn open_beside(program: &str, file: &Path) -> io::Result<()> {
    let program = std::env::current_exe()?
        .with_file_name(program)
        .with_extension(std::env::consts::EXE_EXTENSION);
    std::process::Command::new(program).arg(file).spawn()?;
    Ok(())
}
