//! `xp_sprite_editor [FILE.xp]`

use std::path::Path;
use std::process::ExitCode;

use asciicker_xpedit::app::App;
use asciicker_xpedit::window;

const HELP: &str = "\
usage: xp_sprite_editor [FILE.xp]

Asciicker XP Sprite Editor/Viewer

positional arguments:
  FILE.xp    XP file to open (optional)

options:
  -h, --help  show this help message and exit";

fn main() -> ExitCode {
    let file = std::env::args_os().nth(1);
    if file
        .as_ref()
        .is_some_and(|file| file == "-h" || file == "--help")
    {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let mut app = App::new();
    if let Some(file) = file {
        match app.open(Path::new(&file)) {
            Ok(()) => println!("Auto-loaded: {}", file.display()),
            Err(error) => {
                println!("Failed to auto-load {error}");
                app.message = format!("Error: {error}");
            }
        }
    }
    match window::run(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xp_sprite_editor: {error}");
            ExitCode::FAILURE
        }
    }
}
