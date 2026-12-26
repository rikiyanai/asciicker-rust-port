//! The files of the game: on the disk, or in a browser those that were downloaded.

use bevy::asset::io::{AssetSourceBuilder, AssetSourceId};
use bevy::prelude::*;

pub use store::*;

/// Lets Bevy read the assets from here. Comes before Bevy's `AssetPlugin`.
pub struct FilesPlugin;

impl Plugin for FilesPlugin {
    fn build(&self, app: &mut App) {
        let source = AssetSourceBuilder::new(|| Box::new(asset_reader()));
        app.register_asset_source(AssetSourceId::Default, source);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use std::{fs, io};

    use bevy::asset::io::file::FileAssetReader;
    use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};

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

    /// Where Bevy finds the assets.
    pub fn asset_reader() -> impl AssetReader {
        WholeFiles(FileAssetReader::new("assets"))
    }

    /// Bevy's own reader reserves 8 MB for every open file, which was more than 1 GB when the game
    /// began and asked for all sprites.
    struct WholeFiles(FileAssetReader);

    impl AssetReader for WholeFiles {
        async fn read<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
            let path = self.0.root_path().join(path);
            match fs::read(&path) {
                Ok(content) => Ok(VecReader::new(content)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    Err(AssetReaderError::NotFound(path))
                }
                Err(error) => Err(error.into()),
            }
        }

        async fn read_meta<'a>(
            &'a self,
            path: &'a Path,
        ) -> Result<impl Reader + 'a, AssetReaderError> {
            self.0.read_meta(path).await
        }

        async fn read_directory<'a>(
            &'a self,
            path: &'a Path,
        ) -> Result<Box<PathStream>, AssetReaderError> {
            self.0.read_directory(path).await
        }

        async fn is_directory<'a>(&'a self, path: &'a Path) -> Result<bool, AssetReaderError> {
            self.0.is_directory(path).await
        }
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
    use std::collections::HashMap;
    use std::io::{self, ErrorKind};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, LazyLock, Mutex};
    use std::time::Duration;

    use bevy::asset::io::memory::{Dir, MemoryAssetReader};

    use crate::web_pack::{PackedFile, files_in};

    static FILES: LazyLock<Dir> = LazyLock::new(Dir::default);
    /// Files that are unpacked each time they are read, with their packs.
    static PACKED: LazyLock<Mutex<HashMap<PathBuf, (Arc<Vec<u8>>, PackedFile)>>> =
        LazyLock::new(Mutex::default);

    /// The folder that contains `assets`.
    pub fn base_path() -> PathBuf {
        PathBuf::new()
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        if let Some(file) = FILES.get_asset(path) {
            return Ok(file.value().to_vec());
        }
        let packed = PACKED.lock().unwrap().get(path).cloned();
        let (pack, file) = packed.ok_or(ErrorKind::NotFound)?;
        file.unpack(&pack)
    }

    pub fn is_file(path: &Path) -> bool {
        FILES.get_asset(path).is_some() || PACKED.lock().unwrap().contains_key(path)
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

    /// Adds the files of a pack, which stay packed until [`drop_pack`]. Only
    /// [`read`] finds them.
    pub fn use_pack(pack: Vec<u8>) -> io::Result<()> {
        let files = files_in(&pack)?;
        let pack = Arc::new(pack);
        let files = files.into_iter();
        let files = files.map(|(path, file)| (path.into(), (pack.clone(), file)));
        *PACKED.lock().unwrap() = files.collect();
        Ok(())
    }

    pub fn drop_pack() {
        PACKED.lock().unwrap().clear();
    }

    /// Where Bevy finds the assets.
    pub fn asset_reader() -> MemoryAssetReader {
        MemoryAssetReader {
            root: FILES.get_or_insert_dir(Path::new("assets")),
        }
    }
}
