//! The files of the game as the page downloads them: one pack with what every game needs and
//! one for each map.

use std::io::{self, Read};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};

/// The pack without a map. The page passes it to the game.
pub const BASE_PACK: &str = "game.pack";
/// Names the maps there are as [`PackedMap`]s, the first one is played without another choice.
pub const MAP_LIST: &str = "maps.json";

/// The choice of skins for the page, which `scripts/build-web.sh` puts into it.
pub const SKIN_OPTIONS: &str = "skins.html";

/// What the renderer of the map editor needs besides the map, see [`crate::classic_view`].
pub const EDITOR_PACK: &str = "index.data";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackedMap {
    /// Path of the map.
    pub map: String,
    /// Name of the pack.
    pub pack: String,
}

/// The files of a pack and their paths.
pub fn unpack(pack: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut pack = GzDecoder::new(pack);
    let mut files = Vec::new();
    while let Some(path) = read_part(&mut pack)? {
        let path = String::from_utf8(path).map_err(|_| io::ErrorKind::InvalidData)?;
        let content = read_part(&mut pack)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        files.push((path, content));
    }
    Ok(files)
}

/// `None` at the end.
fn read_part(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut size = Vec::new();
    match input.take(4).read_to_end(&mut size)? {
        0 => return Ok(None),
        4 => {}
        _ => return Err(io::ErrorKind::UnexpectedEof.into()),
    }
    let size = u32::from_le_bytes(size.try_into().unwrap());
    let mut part = Vec::new();
    if input.take(size.into()).read_to_end(&mut part)? < size as usize {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(part))
}

#[cfg(not(target_arch = "wasm32"))]
pub use writer::{write_editor_pack, write_packs};

#[cfg(not(target_arch = "wasm32"))]
mod writer {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use asciicker_sim::a3d::SPRITE_FOLDERS;
    use asciicker_sim::skins::Skins;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;
    use crate::files;
    use crate::maps::load::{Progress, load_without_shadows};
    use crate::maps::{LOCAL_MAP, MapChoice, available_maps};
    use crate::window::FONT_SIZES;

    /// Writes the packs to a folder, with the maps whose paths end like one of `maps`, or with
    /// all. Returns what to print.
    pub fn write_packs(folder: &Path, maps: &[String]) -> Result<String, String> {
        let failed = |error: io::Error| format!("{}: {error}", folder.display());
        fs::create_dir_all(folder).map_err(failed)?;
        let assets = files::base_path().join("assets");
        let fonts = FONT_SIZES.map(|size| assets.join(format!("fonts/cp437_{size}x{size}.png")));
        let folders = ["glyphs", "samples", "sprites"].map(|name| assets.join(name));
        let mut base = read_all(fonts)?;
        base.extend(read_all(files_in(folders))?);

        let installed = available_maps();
        let is_installed = |map: &str| {
            let mut paths = installed.iter().filter_map(|entry| entry.map.as_ref());
            LOCAL_MAP.ends_with(map) || paths.any(|path| path.ends_with(map))
        };
        if let Some(map) = maps.iter().find(|map| !is_installed(map)) {
            return Err(format!("{map} is not one of the installed maps"));
        }

        let mut list = Vec::new();
        let mut report = String::new();
        let mut write = |name: &str, files: &BTreeMap<String, Vec<u8>>| {
            let pack = pack(files);
            report += &format!("{name}: {} files, {} bytes\n", files.len(), pack.len());
            fs::write(folder.join(name), pack)
        };
        for entry in installed {
            let chosen = |map: &String| entry.map.as_ref().is_some_and(|path| path.ends_with(map));
            if !maps.is_empty() && entry.map.is_some() && !maps.iter().any(chosen) {
                continue;
            }
            let is_default = entry.map.is_none();
            let choice = MapChoice {
                map: entry.map,
                ..MapChoice::default()
            };
            let (loaded, read) =
                files::record(|| load_without_shadows(&choice, &Progress::default()));
            let (loaded, _) = loaded.map_err(|error| error.to_string())?;
            let map = match is_default {
                true => LOCAL_MAP.to_string(),
                false => pack_path(&loaded.map.path)?,
            };
            let mut files = BTreeMap::new();
            for file in read {
                let path = match file == loaded.map.path {
                    true => map.clone(),
                    false => pack_path(&file)?,
                };
                if !base.contains_key(&path) {
                    files.insert(path, fs::read(&file).map_err(failed)?);
                }
            }
            let name = map.trim_start_matches("assets/").trim_start_matches("a3d/");
            let pack = format!("{}.pack", name.trim_end_matches(".a3d").replace('/', "-"));
            write(&pack, &files).map_err(failed)?;
            list.push(PackedMap { map, pack });
        }
        let list = serde_json::to_vec(&list).map_err(|error| error.to_string())?;
        fs::write(folder.join(MAP_LIST), list).map_err(failed)?;
        write(BASE_PACK, &base).map_err(failed)?;
        fs::write(folder.join(SKIN_OPTIONS), skin_options()).map_err(failed)?;
        Ok(report)
    }

    pub(super) fn skin_options() -> String {
        let option = |alias: &str| {
            let (first, rest) = alias.split_at(1);
            let name = format!("{}{}", first.to_uppercase(), rest.replace('_', " "));
            format!("      <option value=\"{alias}\">{name}</option>\n")
        };
        let skins = Skins::built_in().choices();
        skins.map(|(alias, _)| option(alias)).collect()
    }

    pub fn write_editor_pack(folder: &Path) -> Result<(), String> {
        let assets = files::base_path().join("assets");
        let folders = ["glyphs"].into_iter().chain(SPRITE_FOLDERS);
        let folders: Vec<_> = folders.map(|name| assets.join(name)).collect();
        let files = read_all(files_in(folders))?;
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(folder.join(EDITOR_PACK), pack(&files)))
            .map_err(|error| format!("{}: {error}", folder.display()))
    }

    /// The contents of files by their paths in a pack.
    fn read_all(
        files: impl IntoIterator<Item = PathBuf>,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let read = |file: PathBuf| {
            let content =
                fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
            Ok((pack_path(&file)?, content))
        };
        files.into_iter().map(read).collect()
    }

    /// All files in folders and the folders in them.
    fn files_in(folders: impl Into<Vec<PathBuf>>) -> Vec<PathBuf> {
        let mut folders = folders.into();
        let mut found = Vec::new();
        while let Some(folder) = folders.pop() {
            for path in files::list(&folder) {
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    /// The path from the folder that contains `assets`.
    fn pack_path(file: &Path) -> Result<String, String> {
        let base = files::base_path();
        let path = file.strip_prefix(&base).map_err(|_| {
            let (file, base) = (file.display(), base.display());
            format!("{file} is not in {base}")
        })?;
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        Ok(parts.join("/"))
    }

    pub(super) fn pack(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        let mut pack = GzEncoder::new(Vec::new(), Compression::best());
        for part in files
            .iter()
            .flat_map(|(path, content)| [path.as_bytes(), content])
        {
            let size = u32::try_from(part.len()).expect("files are small");
            pack.write_all(&size.to_le_bytes()).expect("memory");
            pack.write_all(part).expect("memory");
        }
        pack.finish().expect("memory")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn packs_give_back_their_files() {
        let files = [("a/b.txt", &b"text"[..]), ("empty", b"")];
        let files = files.map(|(path, content)| (path.to_string(), content.to_vec()));
        let pack = writer::pack(&BTreeMap::from(files.clone()));
        assert_eq!(unpack(&pack).unwrap(), files);
        assert!(unpack(&pack[..pack.len() / 2]).is_err());
    }

    #[test]
    fn the_page_offers_all_skins() {
        let options = writer::skin_options();
        assert_eq!(options.lines().count(), 5);
        let first = options.lines().next().unwrap().trim();
        assert_eq!(first, r#"<option value="adventurer">Adventurer</option>"#);
        let page = include_str!("../web/index.html");
        assert_eq!(
            page.lines()
                .filter(|line| line.trim() == "__SKINS__")
                .count(),
            1
        );
    }
}
