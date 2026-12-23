//! Two read-only terminal programs for the sprite sheets, ported from the Python tools of
//! AsciickerY92-normalized-xp-sprite-inspector:
//!
//! - `source_layer_contract_viewer`: every layer of a sheet with the reviewed role of each cell.
//! - `xp_uv_body_viewer`: body regions and sheet coordinates, a browser for raw layers, a dump.

pub mod anchor;
pub mod browser;
pub mod cli;
pub mod contract;
pub mod contract_view;
pub mod ledger;
pub mod semantic;
pub mod sheet;
pub mod terminal;
pub mod text;
pub mod uv_data;

use std::path::{Path, PathBuf};

/// Why a viewer stops: the text goes to standard error.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

/// `Err` with a formatted text.
macro_rules! fail {
    ($($text:tt)*) => { return Err($crate::Error(format!($($text)*))) };
}
pub(crate) use fail;

/// The folder that holds `assets/sprites` and `output`, and that shown paths are relative to:
/// the folder of the program if it has the assets, otherwise the source tree.
pub fn root() -> PathBuf {
    let program = std::env::current_exe().ok();
    match program.as_deref().and_then(Path::parent) {
        Some(folder) if folder.join("assets/sprites").is_dir() => folder.to_path_buf(),
        _ => Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    }
}

/// The data file `name`: beside the program, or in the source tree.
pub fn data_file(name: &str) -> PathBuf {
    let program = std::env::current_exe().ok();
    match program.as_deref().and_then(Path::parent) {
        Some(folder) if folder.join("data").join(name).is_file() => folder.join("data").join(name),
        _ => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join(name),
    }
}

/// The absolute path without links and `..`, in the usual spelling of the system.
pub fn resolve(path: &Path) -> PathBuf {
    let Ok(full) = path.canonicalize() else {
        return std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    };
    match full.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(plain) if !plain.starts_with("UNC") => PathBuf::from(plain),
        _ => full,
    }
}

/// The path relative to `root` with `/`, or the path as it is when it lies elsewhere.
pub fn shown_path(path: &Path, root: &Path) -> String {
    match resolve(path).strip_prefix(resolve(root)) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => path.display().to_string(),
    }
}

/// The JSON value of a gzip file.
pub fn read_packed<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let file = std::fs::File::open(path)
        .map_err(|error| Error(format!("cannot read {}: {error}", path.display())))?;
    let reader = std::io::BufReader::new(flate2::read::GzDecoder::new(file));
    serde_json::from_reader(reader)
        .map_err(|error| Error(format!("{} is damaged: {error}", path.display())))
}

/// Writes `value` as JSON in a gzip file.
pub fn write_packed<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut writer = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    serde_json::to_writer(&mut writer, value)?;
    writer.finish()?.sync_all()
}
