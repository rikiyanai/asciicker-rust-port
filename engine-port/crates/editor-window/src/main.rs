//! `asciiid`, the map editor.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asciicker_editor::assets::Library;
use asciicker_editor::remote::write_out;
use asciicker_editor::session::Editor;
use asciicker_editor::window::NoWindow;
use asciicker_editor_window::app;
use asciicker_editor_window::desk::Desk;
use asciicker_engine::commands::check_assets;
use asciicker_engine::crash;
use asciicker_engine::files::base_path;
use bevy::app::AppExit;

const USAGE: &str = include_str!("usage.txt");
const WINDOW: [u32; 2] = [800, 600];
const SMALLEST_WINDOW: [u32; 2] = [320, 240];
const MATERIAL_PROOF: &str = "FL4131_ASCIIID_EXTENDED_MATERIAL_PROOF";

#[derive(Debug, Default, PartialEq)]
struct Options {
    map: Option<PathBuf>,
    sprite: Option<String>,
    script: Option<PathBuf>,
    port: Option<String>,
    reads_commands: bool,
    is_batch: bool,
    is_material_proof: bool,
    is_quiet: bool,
    starts_with_sprites: bool,
}

impl Options {
    /// As in C++ unknown options are ignored. `None` if somebody asks for help.
    fn parse(args: impl IntoIterator<Item = String>) -> Option<Self> {
        let args: Vec<String> = args.into_iter().collect();
        if args.iter().any(|arg| arg == "--help" || arg == "-h") {
            return None;
        }
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--test-script" => options.script = args.next().map(PathBuf::from),
                "--mcp" => options.reads_commands = true,
                "--batch" | "--headless-batch" => options.is_batch = true,
                "--fl4131-material-proof" => options.is_material_proof = true,
                "--cdp" => options.port = args.next(),
                "--map" => options.map = args.next().map(PathBuf::from),
                "--sprite" => options.sprite = args.next(),
                "--viewer" => options.is_quiet = true,
                "--sprite-browser" => options.starts_with_sprites = true,
                _ if !arg.starts_with('-') => options.map = Some(arg.into()),
                _ => {}
            }
        }
        Some(options)
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args();
    let program = args.next().unwrap_or_default();
    let Some(options) = Options::parse(args) else {
        write_out(USAGE);
        return ExitCode::SUCCESS;
    };
    let base = base_path();
    if options.reads_commands {
        write_out("[MCP] Mode enabled\n");
    }
    if !options.is_quiet || options.is_batch || options.reads_commands {
        write_out(&format!(
            "exec path: {program}\nBASE PATH: {}\n",
            base.display()
        ));
    }
    let has_window = !options.is_batch && !options.is_material_proof && options.script.is_none();
    // The console of an editor that was started from the desktop closes with it. A program that
    // sends commands would not answer the message.
    let shows_error = has_window && !options.reads_commands && std::io::stderr().is_terminal();
    let result = match has_window {
        true => crash::run(crash::report_file(), || edit(options, &base)),
        false => edit(options, &base),
    };
    match result {
        Ok(AppExit::Success) => ExitCode::SUCCESS,
        Ok(AppExit::Error(code)) => ExitCode::from(code.get()),
        Err(error) => {
            write_out(&format!("[EDITOR] {error}\n"));
            if shows_error {
                crash::show(&error);
            }
            ExitCode::FAILURE
        }
    }
}

fn edit(options: Options, base: &Path) -> Result<AppExit, String> {
    let assets = base.join("assets");
    let mut editor = Editor::new(Library::new(&assets));
    if options.is_material_proof {
        let output = editor.command(MATERIAL_PROOF, &mut NoWindow);
        let output = output.unwrap_or_default();
        write_out(&output);
        return Ok(match output.contains("PASS") {
            true => AppExit::Success,
            false => AppExit::error(),
        });
    }
    if let Some(map) = &options.map
        && let Err(error) = editor.load(map)
    {
        return Err(format!("Failed to load map: {} ({error})", map.display()));
    }
    if let Some(script) = &options.script {
        return Ok(run_script(&mut editor, script));
    }

    if !options.is_batch {
        check_assets()?;
    }

    let size = window_size();
    let mut desk = Desk::new(editor, &assets, size);
    if options.starts_with_sprites {
        desk.bench.show_sprites();
    }
    if let Some(sprite) = &options.sprite
        && !desk.bench.activate_sprite(sprite)
    {
        write_out(&format!(
            "[EDITOR] Failed to activate startup sprite: {sprite}\n"
        ));
    }
    if options.is_batch {
        app::run_batch(&mut desk);
        return Ok(AppExit::Success);
    }
    if options.reads_commands {
        desk.remote.read_input();
    }
    if let Some(port) = &options.port {
        let is_listening = port.parse().ok().filter(|&port| port > 0);
        match is_listening.map(|port| desk.remote.listen(port)) {
            Some(Ok(_)) => write_out(&format!("[CDP] Listening on localhost:{port}\n")),
            Some(Err(error)) => write_out(&format!("[CDP] Error: port {port}: {error}\n")),
            None => write_out(&format!("[CDP] Error: invalid port {port}\n")),
        }
    }
    Ok(app::run(desk, size))
}

fn run_script(editor: &mut Editor, script: &Path) -> AppExit {
    let name = script.display();
    let Ok(text) = std::fs::read_to_string(script) else {
        write_out(&format!("[Test] Error opening script: {name}\n"));
        return AppExit::error();
    };
    write_out(&format!("[Test] Running script: {name}\n"));
    editor.run_test_script(&text, |line| write_out(&format!("[Test] {line}\n")));
    write_out("[Test] Script execution complete.\n");
    AppExit::Success
}

fn window_size() -> [u32; 2] {
    let names = [
        "ASCIICKER_INITIAL_WINDOW_WIDTH",
        "ASCIICKER_INITIAL_WINDOW_HEIGHT",
    ];
    let wanted = names.map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    if wanted.iter().all(Option::is_none) {
        return WINDOW;
    }
    let size = [0, 1].map(|i| match &wanted[i] {
        Some(value) => value.parse().unwrap_or(0).max(SMALLEST_WINDOW[i]),
        None => WINDOW[i],
    });
    write_out(&format!(
        "[EDITOR] [FL-4131] initial window size override: {}x{}\n",
        size[0], size[1]
    ));
    size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_options() {
        let parse = |line: &str| Options::parse(line.split_whitespace().map(String::from));
        assert_eq!(parse("a.a3d --help"), None);
        let options = parse("--cdp 9222 --what a.a3d --map b.a3d --sprite wolf").unwrap();
        assert_eq!(
            options,
            Options {
                map: Some("b.a3d".into()),
                sprite: Some("wolf".into()),
                port: Some("9222".into()),
                ..Options::default()
            }
        );
        assert!(parse("--headless-batch").unwrap().is_batch);
    }
}
