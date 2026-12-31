//! The files of the game as the page downloads them: one pack with what every game needs and
//! one for each map.
//!
//! Every file is compressed by itself, so that a map does not have to be there as a whole before
//! it is read: the files of the town of Numabe are 231 MB. A pack has for every file the length
//! of its path, the path, its size, the size compressed and the compressed content, and then a
//! checksum. Numbers have 32 bits, the lowest first.

use std::io::{self, ErrorKind, Read};
use std::ops::Range;

use flate2::Crc;
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};

/// The pack without a map. The page passes it to the game.
pub const BASE_PACK: &str = "game.pack";
/// Names the maps there are as [`PackedMap`]s, the first one is played without another choice.
pub const MAP_LIST: &str = "maps.json";

/// The choice of skins for the page, which `scripts/build-web.sh` puts into it.
pub const SKIN_OPTIONS: &str = "skins.html";

/// The notices of everything in the packs, for people to read.
pub const NOTICES: &str = "notices.txt";

/// What the renderer of the map editor needs besides the map, see [`crate::classic_view`].
pub const EDITOR_PACK: &str = "index.data";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackedMap {
    /// Path of the map.
    pub map: String,
    /// Name of the pack.
    pub pack: String,
    /// As in the menu of the game, for the page to choose from.
    pub title: String,
    /// It has no title of its own but is called like its file, as maps for tests are.
    pub is_other: bool,
}

/// Where a file is in a pack.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedFile {
    pub size: usize,
    /// The compressed content.
    pub place: Range<usize>,
}

impl PackedFile {
    pub fn unpack(&self, pack: &[u8]) -> io::Result<Vec<u8>> {
        let packed = pack.get(self.place.clone());
        let packed = packed.ok_or(ErrorKind::UnexpectedEof)?;
        let mut content = Vec::with_capacity(self.size);
        let mut input = ZlibDecoder::new(packed).take(self.size as u64);
        match input.read_to_end(&mut content)? == self.size {
            true => Ok(content),
            false => Err(ErrorKind::UnexpectedEof.into()),
        }
    }
}

/// Finds the files of a pack, by path. Fails if the pack is not whole.
pub fn files_in(pack: &[u8]) -> io::Result<Vec<(String, PackedFile)>> {
    let (body, sum) = pack.split_last_chunk().ok_or(ErrorKind::UnexpectedEof)?;
    let mut crc = Crc::new();
    crc.update(body);
    if crc.sum() != u32::from_le_bytes(*sum) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut at = 0;
    let mut place = |size: usize| {
        let place = at..size.checked_add(at)?;
        at = place.end;
        body.get(place.clone()).map(|part| (place, part))
    };
    let mut files = Vec::new();
    while let Some((_, size)) = place(4) {
        let number = |part: &[u8]| Some(u32::from_le_bytes(part.try_into().ok()?) as usize);
        let file = (|| {
            let path = String::from_utf8(place(number(size)?)?.1.to_vec()).ok()?;
            let size = number(place(4)?.1)?;
            let packed_size = number(place(4)?.1)?;
            let (place, _) = place(packed_size)?;
            Some((path, PackedFile { size, place }))
        })();
        files.push(file.ok_or(ErrorKind::InvalidData)?);
    }
    Ok(files)
}

/// The files of a pack and their paths.
pub fn unpack(pack: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    let files = files_in(pack)?.into_iter();
    files
        .map(|(path, file)| Ok((path, file.unpack(pack)?)))
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
pub use writer::{write_editor_pack, write_packs};

#[cfg(not(target_arch = "wasm32"))]
mod writer {
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use asciicker_sim::a3d::SPRITE_FOLDERS;
    use asciicker_sim::catalog;
    use asciicker_sim::skins::Skins;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;
    use crate::files;
    use crate::maps::load::{Progress, load_without_shadows, shadow_file};
    use crate::maps::{LOCAL_MAP, MapChoice, available_maps, has_title};
    use crate::terrain::shadow;
    use crate::window::FONT_SIZES;
    use crate::world::RuntimeWorld;
    use crate::world::instance::RuntimeInstance;

    /// If a map is meant by a name such as `big_map.a3d` or `numabe/big_map.a3d`. Another map whose
    /// name only ends like that is not: it could be published by accident.
    pub(super) fn is_named(map: &str, name: &str) -> bool {
        Path::new(map).ends_with(name)
    }

    /// What has terms of its own in every copy of the game.
    const GENERAL_NOTICES: &str = include_str!("../assets/NOTICES.txt");

    /// The notices that came with a map: those in `NAME.licenses` beside it, and those of a folder
    /// that was made for this map, such as the town of Numabe.
    pub(super) fn notices_of(map: &Path) -> io::Result<String> {
        let mut paths: Vec<_> = files::list(&map.with_extension("licenses")).collect();
        paths.sort();
        paths.extend(["NOTICE.txt", "ATTRIBUTION.md"].map(|name| map.with_file_name(name)));
        paths.retain(|path| path.is_file());
        let mut notices = String::new();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let text = fs::read_to_string(&path)?;
            notices += &format!("\n--- {name} ---\n\n{}\n", text.trim_end());
        }
        Ok(notices)
    }

    /// Writes the packs to a folder, with the maps that one of `maps` names, or with all. Returns
    /// what to print.
    pub fn write_packs(folder: &Path, maps: &[String]) -> Result<String, String> {
        let failed = |error: io::Error| format!("{}: {error}", folder.display());
        fs::create_dir_all(folder).map_err(failed)?;
        let assets = files::base_path().join("assets");
        let fonts = FONT_SIZES.map(|size| assets.join(format!("fonts/cp437_{size}x{size}.png")));
        let folders = ["glyphs", "samples", "sprites"].map(|name| assets.join(name));
        let mut base = read_all(fonts)?;
        base.extend(read_all(files_below(folders))?);

        let installed = available_maps();
        let is_installed = |map: &str| {
            let mut paths = installed.iter().filter_map(|entry| entry.map.as_ref());
            is_named(LOCAL_MAP, map) || paths.any(|path| is_named(path, map))
        };
        if let Some(map) = maps.iter().find(|map| !is_installed(map)) {
            return Err(format!("{map} is not one of the installed maps"));
        }

        let mut list = Vec::new();
        let mut notices = GENERAL_NOTICES.to_string();
        let mut report = String::new();
        let mut write = |name: &str, files: &BTreeMap<String, Vec<u8>>| {
            let pack = pack(files);
            report += &format!("{name}: {} files, {} bytes\n", files.len(), pack.len());
            fs::write(folder.join(name), pack)
        };
        for entry in installed {
            let chosen = |map: &String| entry.map.as_ref().is_some_and(|path| is_named(path, map));
            if !maps.is_empty() && entry.map.is_some() && !maps.iter().any(chosen) {
                continue;
            }
            let is_default = entry.map.is_none();
            let title = entry.title;
            let choice = MapChoice {
                map: entry.map,
                ..MapChoice::default()
            };
            let (loaded, read) =
                files::record(|| load_without_shadows(&choice, &Progress::default()));
            let (mut loaded, mut shadows) = loaded.map_err(|error| error.to_string())?;
            // The game itself leaves them out. In a page nobody would see the warning.
            let missing = missing_meshes(&loaded.world, &loaded.meshes.loaded);
            if !missing.is_empty() {
                let map = loaded.map.path.display();
                let names = missing.into_iter().collect::<Vec<_>>().join(", ");
                return Err(format!(
                    "{map} needs meshes that are missing or damaged: {names}\n\
                     Run scripts/fetch_assets.sh first (scripts/fetch_numabe.sh for Numabe, \
                     scripts/fetch_shared_maps.py for the shared maps)."
                ));
            }
            shadows.advance(&mut loaded.terrain, &loaded.meshes.loaded, usize::MAX);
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
            let path = shadow_file(Path::new(&map)).to_string_lossy().into_owned();
            files.insert(path, shadow::stored(&loaded.terrain));
            let name = map.trim_start_matches("assets/").trim_start_matches("a3d/");
            let own = notices_of(&loaded.map.path)
                .map_err(|error| format!("the notices of {name}: {error}"))?;
            if !own.is_empty() {
                notices += &format!("\n\n========== The map {name} ==========\n{own}");
            }
            let pack = format!("{}.pack", name.trim_end_matches(".a3d").replace('/', "-"));
            write(&pack, &files).map_err(failed)?;
            list.push(PackedMap {
                map,
                pack,
                title,
                is_other: !has_title(&loaded.map.path),
            });
        }
        let list = serde_json::to_vec(&list).map_err(|error| error.to_string())?;
        fs::write(folder.join(MAP_LIST), list).map_err(failed)?;
        fs::write(folder.join(NOTICES), notices).map_err(failed)?;
        write(BASE_PACK, &base).map_err(failed)?;
        fs::write(folder.join(SKIN_OPTIONS), skin_options()).map_err(failed)?;
        Ok(report)
    }

    /// File names of the meshes of a map and of the blocks, which players bring to every map, that
    /// were not loaded.
    pub(super) fn missing_meshes<T>(
        world: &RuntimeWorld,
        loaded: &HashMap<String, T>,
    ) -> BTreeSet<String> {
        let looks = catalog::ITEMS.iter().flat_map(|item| item.looks());
        let blocks = looks.filter_map(|look| Some(format!("{}.akm", look.mesh?)));
        let placed = world
            .instances
            .iter()
            .filter_map(|instance| match instance {
                RuntimeInstance::Mesh { mesh_id, .. } => Some(mesh_id.clone()),
                _ => None,
            });
        blocks
            .chain(placed)
            .filter(|mesh| !loaded.contains_key(mesh))
            .collect()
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
        let files = read_all(files_below(folders))?;
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(folder.join(EDITOR_PACK), pack(&files)))
            .and_then(|()| fs::write(folder.join(NOTICES), GENERAL_NOTICES))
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
    fn files_below(folders: impl Into<Vec<PathBuf>>) -> Vec<PathBuf> {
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
        let size = |part: &[u8]| {
            let size = u32::try_from(part.len()).expect("files are small");
            size.to_le_bytes()
        };
        let mut pack = Vec::new();
        for (path, content) in files {
            let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
            packed.write_all(content).expect("memory");
            let packed = packed.finish().expect("memory");
            pack.extend(size(path.as_bytes()));
            pack.extend(path.as_bytes());
            pack.extend(size(content));
            pack.extend(size(&packed));
            pack.extend(packed);
        }
        let mut crc = Crc::new();
        crc.update(&pack);
        pack.extend(crc.sum().to_le_bytes());
        pack
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use super::*;
    use crate::asset_loader::a3d_world::A3dWorld;
    use crate::world::RuntimeWorld;

    #[test]
    fn packs_give_back_their_files() {
        let files = [("a/b.txt", &b"text"[..]), ("empty", b"")];
        let files = files.map(|(path, content)| (path.to_string(), content.to_vec()));
        let pack = writer::pack(&BTreeMap::from(files.clone()));
        assert_eq!(unpack(&pack).unwrap(), files);
        for end in 0..pack.len() {
            assert!(files_in(&pack[..end]).is_err(), "{end}");
        }
        for i in 0..pack.len() {
            let mut damaged = pack.clone();
            damaged[i] ^= 4;
            assert!(files_in(&damaged).is_err(), "{i}");
        }
    }

    #[test]
    fn only_maps_with_the_whole_name_are_packed() {
        for map in ["/x/assets/a3d/big.a3d", "/x/assets/a3d/numabe/big.a3d"] {
            assert!(writer::is_named(map, "big.a3d"), "{map}");
        }
        assert!(!writer::is_named("/x/assets/a3d/very_big.a3d", "big.a3d"));
        assert!(!writer::is_named("/x/assets/a3d/big.a3d", "numabe/big.a3d"));
    }

    #[test]
    fn maps_bring_their_notices() {
        let folder = std::env::temp_dir().join(format!("asciicker-notices-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("garden.licenses")).unwrap();
        std::fs::create_dir_all(folder.join("town")).unwrap();
        for (file, text) in [
            ("garden.licenses/b.txt", "Thinker\n"),
            ("garden.licenses/a.txt", "David, © somebody\n\n"),
            ("town/NOTICE.txt", "OpenStreetMap"),
        ] {
            std::fs::write(folder.join(file), text).unwrap();
        }
        let notices = |map: &str| writer::notices_of(&folder.join(map)).unwrap();
        let garden = "\n--- a.txt ---\n\nDavid, © somebody\n\n--- b.txt ---\n\nThinker\n";
        assert_eq!(notices("garden.a3d"), garden);
        assert_eq!(
            notices("town/output.a3d"),
            "\n--- NOTICE.txt ---\n\nOpenStreetMap\n"
        );
        assert_eq!(notices("plain.a3d"), "");
        // Better no page than one that leaves them out.
        std::fs::write(folder.join("garden.licenses/c.txt"), b"\xff").unwrap();
        assert!(writer::notices_of(&folder.join("garden.a3d")).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_page_without_a_mesh_is_not_made() {
        let world = RuntimeWorld::build_from_parsed(&A3dWorld {
            format_version: 0,
            instances: Vec::new(),
        });
        let nothing = HashMap::<String, ()>::new();
        let missing = writer::missing_meshes(&world, &nothing);
        assert!(missing.contains("legacy_yy_block_mesh.akm"), "{missing:?}");
        let all = missing.into_iter().map(|mesh| (mesh, ())).collect();
        assert!(writer::missing_meshes(&world, &all).is_empty());
    }

    #[test]
    fn the_page_links_the_notices() {
        let page = include_str!("../web/index.html");
        assert!(page.contains(&format!("href=\"{NOTICES}?v=__VERSION__\"")));
    }

    #[test]
    fn the_page_offers_all_skins() {
        let options = writer::skin_options();
        assert_eq!(options.lines().count(), 6);
        assert!(options.contains(r#"value="cooker""#));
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
