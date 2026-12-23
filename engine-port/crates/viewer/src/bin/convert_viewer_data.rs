//! Packs the JSON contracts into the data files of the two viewers.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asciicker_viewer::cli::{CELL_CONTRACT, CONTRACT_DATA, INSPECTOR_DATA};
use asciicker_viewer::uv_data::UvData;
use asciicker_viewer::{Error, Result, ledger, root, write_packed};
use clap::Parser;

/// Packs the JSON contracts into the data files of the viewers. Checks the hash of every sheet
/// and layer, and every cell, against the .xp files.
#[derive(Parser)]
struct Args {
    /// A copy of the repository AsciickerY92-normalized-xp-sprite-inspector
    inspector: PathBuf,
    /// custom_source_contract.json of the game
    custom: PathBuf,
    /// Folder of the .xp files [default: assets/sprites]
    #[arg(long, value_name = "DIR")]
    sprites: Option<PathBuf>,
    /// Where the data files go
    #[arg(long, value_name = "DIR", default_value = concat!(env!("CARGO_MANIFEST_DIR"), "/data"))]
    out: PathBuf,
}

fn convert(args: &Args) -> Result<()> {
    let maps = args.inspector.join("docs/research/ascii/semantic_maps");
    let sprites = args
        .sprites
        .clone()
        .unwrap_or_else(|| root().join("assets/sprites"));
    let mut contract = ledger::read(&maps, &maps.join(CELL_CONTRACT), Some(&sprites))?;
    contract.custom = ledger::read_custom(&args.custom, &sprites)?;
    println!(
        "{} sheets, {} layers, {} cells checked; {} custom sheets",
        contract.totals.sheets,
        contract.layers.len(),
        contract.totals.raw_cells,
        contract.custom.sheets.len()
    );
    write(&args.out.join(CONTRACT_DATA), &contract)?;
    let regions = UvData::from_json(&maps.join("player-1100-anchors.json"))?;
    write(&args.out.join(INSPECTOR_DATA), &regions)
}

fn write(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    let failed = |error| Error(format!("cannot write {}: {error}", path.display()));
    write_packed(path, value).map_err(failed)?;
    let size = path.metadata().map_err(failed)?.len();
    println!("{}: {size} bytes", path.display());
    Ok(())
}

fn main() -> ExitCode {
    match convert(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
