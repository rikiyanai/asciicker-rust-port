//! The files of the game: on the disk, or in a browser those that were downloaded.

pub use store::*;

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use std::{fs, io};

    use bevy::asset::io::file::FileAssetReader;

    static RECORD: Mutex<Option<BTreeSet<PathBuf>>> = Mutex::new(None);

    /// The folder that contains `assets`.
    pub fn base_path() -> PathBuf {
        FileAssetReader::get_base_path()
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let content = fs::read(path)?;
        if let Some(record) = &mut *RECORD.lock().unwrap() {
            record.insert(path.to_path_buf());
        }
        Ok(content)
    }

    /// Also returns all files that were read meanwhile.
    pub fn record<T>(run: impl FnOnce() -> T) -> (T, BTreeSet<PathBuf>) {
        *RECORD.lock().unwrap() = Some(BTreeSet::new());
        let result = run();
        let record = RECORD.lock().unwrap().take();
        (result, record.unwrap_or_default())
    }

    pub fn is_file(path: &Path) -> bool {
        path.is_file()
    }

    /// Write a file for the player beside `assets`.
    pub fn save(name: &str, content: &[u8]) -> io::Result<()> {
        fs::write(base_path().join(name), content)
    }

    pub fn unix_time() -> Duration {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.unwrap_or_default()
    }

    /// The files and folders in a folder.
    pub fn list(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path())
    }
}

#[cfg(target_arch = "wasm32")]
mod store {
    use std::io::{self, ErrorKind};
    use std::path::{Path, PathBuf};
    use std::sync::LazyLock;
    use std::time::Duration;

    use bevy::asset::io::memory::{Dir, MemoryAssetReader};

    static FILES: LazyLock<Dir> = LazyLock::new(Dir::default);

    /// The folder that contains `assets`.
    pub fn base_path() -> PathBuf {
        PathBuf::new()
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let file = FILES.get_asset(path).ok_or(ErrorKind::NotFound)?;
        Ok(file.value().to_vec())
    }

    pub fn is_file(path: &Path) -> bool {
        FILES.get_asset(path).is_some()
    }

    /// Hand a file to the player.
    pub fn save(name: &str, content: &[u8]) -> io::Result<()> {
        crate::web::save(name, content);
        Ok(())
    }

    pub fn unix_time() -> Duration {
        Duration::from_secs_f64(js_sys::Date::now() / 1000.0)
    }

    pub fn add(path: &str, content: Vec<u8>) {
        FILES.insert_asset(Path::new(path), content);
    }

    pub fn remove(path: &str) {
        FILES.remove_asset(Path::new(path));
    }

    /// Where Bevy finds the assets.
    pub fn asset_reader() -> MemoryAssetReader {
        MemoryAssetReader {
            root: FILES.get_or_insert_dir(Path::new("assets")),
        }
    }
}
