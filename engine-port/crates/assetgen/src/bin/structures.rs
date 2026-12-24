use std::path::PathBuf;
use std::process::ExitCode;

use asciicker_assetgen::structures;
use clap::Parser;

/// Draws the sheets and meshes of all structures in crates/sim/structures.json. Files that show the
/// right thing already stay as they are.
#[derive(Debug, Parser)]
#[command(name = "structures")]
struct Args {
    /// Only name the files that show something else than the boxes
    #[arg(long)]
    check: bool,
    /// The folder with "sprites" and "meshes"
    #[arg(default_value = "assets")]
    assets: PathBuf,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match structures::update(&args.assets, !args.check) {
        Ok(outdated) => {
            for file in &outdated {
                let what = if args.check { "outdated" } else { "written" };
                println!("{what}: {file}");
            }
            println!("{} files changed", outdated.len());
            ExitCode::from(u8::from(args.check && !outdated.is_empty()))
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
