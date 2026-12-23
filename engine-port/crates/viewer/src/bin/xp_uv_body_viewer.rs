use std::process::ExitCode;

use asciicker_viewer::cli::{InspectorArgs, execute};
use asciicker_viewer::{root, terminal::window_size};
use clap::Parser;

const SIZE: (usize, usize) = (120, 32);

fn main() -> ExitCode {
    execute(
        InspectorArgs::parse().program(&root(), window_size(SIZE).0),
        SIZE,
    )
}
