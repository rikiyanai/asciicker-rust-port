//! The maps that come with the game.

use std::path::{Path, PathBuf};

use asciicker_sim::map_data::MapItem;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::files;
use crate::terrain::RuntimeTerrain;

/// Where an own copy of the original map can be, and where the one of the repository is.
pub const LOCAL_MAP: &str = "assets/original_game_map_y8.a3d";
const TRACKED_MAP: &str = "../ORIGINALGAMEgame_map_y8.a3d";

/// What a map file does not say about itself.
pub(super) struct KnownMap {
    /// Name, with a folder if others have the same.
    file: &'static str,
    title: &'static str,
    /// For maps without a start that do not reach the default one.
    pub start: Option<[f32; 2]>,
    /// Definition and place on the ground of items that are missing in the map.
    items: &'static [(u16, [f32; 2])],
}

impl KnownMap {
    pub fn items(&self, terrain: &RuntimeTerrain) -> impl Iterator<Item = MapItem> {
        self.items.iter().map(|&(definition, [x, y])| {
            let ground = terrain.interpolate_height(x as f64, y as f64);
            MapItem {
                definition,
                style: 0,
                pos: [x, y, ground.unwrap_or(0.0) as f32 * HEIGHT_SCALE as f32],
                story_id: -1,
            }
        })
    }
}

const fn known(file: &'static str, title: &'static str) -> KnownMap {
    KnownMap {
        file,
        title,
        start: None,
        items: &[],
    }
}

/// The start of `work.a3d`, a later version of the campus.
const CAMPUS_START: Option<[f32; 2]> = Some([978.86, 986.82]);

/// The original map is older than mounts and blocks.
const NEW_ITEMS: &[(u16, [f32; 2])] = &[
    (412, [14.0, 6.0]),
    (413, [-14.0, 6.0]),
    (420, [8.0, 22.0]),
    (420, [10.0, 22.0]),
    (420, [12.0, 22.0]),
    (420, [14.0, 22.0]),
    (421, [8.0, 18.0]),
    (421, [11.0, 18.0]),
    (422, [2.0, 22.0]),
    (423, [-5.0, 20.0]),
];

/// In the order of the menu.
const KNOWN_MAPS: &[KnownMap] = &[
    KnownMap {
        // Its middle is under water.
        start: Some([0.0, 15.0]),
        items: NEW_ITEMS,
        ..known("ORIGINALGAMEgame_map_y8.a3d", "ORIGINAL MAP")
    },
    known("game_map_y8.a3d", "ROCKET"),
    KnownMap {
        start: CAMPUS_START,
        ..known("sbu_work.a3d", "STONY BROOK")
    },
    KnownMap {
        start: CAMPUS_START,
        ..known("sbu_work2.a3d", "STONY BROOK 2")
    },
    known("work.a3d", "STONY BROOK 3"),
    known("sandbox_20x20.a3d", "SANDBOX"),
    known("game_map_y8_extended_sandbox.a3d", "EXTENDED SANDBOX"),
    known("fl4131_kana_math_demo.a3d", "KANA DEMO"),
    known("big_map.a3d", "BIG MAP"),
    known("game_map_y8_s3_local.a3d", "SPHERE"),
    known("numabe_town/output.a3d", "NUMABE TOWN"),
];

pub(super) fn find(map: &Path) -> Option<&'static KnownMap> {
    if map.ends_with(LOCAL_MAP) {
        return KNOWN_MAPS.first();
    }
    KNOWN_MAPS.iter().find(|known| map.ends_with(known.file))
}

/// A map for the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct MapEntry {
    /// In capitals, digits, spaces and points, for the large font.
    pub title: String,
    /// For `MapChoice::map`.
    pub map: Option<String>,
}

/// The maps in `assets/a3d` and the folders in it. The original map is first, then those with a
/// title, then the others by name.
pub fn available_maps() -> Vec<MapEntry> {
    let mut files = other_maps();
    let rank = |file: &PathBuf| {
        let known = KNOWN_MAPS
            .iter()
            .position(|known| file.ends_with(known.file));
        known.unwrap_or(usize::MAX)
    };
    files.sort_by_cached_key(|file| (rank(file), file.clone()));

    let mut maps = vec![MapEntry {
        title: KNOWN_MAPS[0].title.to_string(),
        map: None,
    }];
    maps.extend(files.iter().map(|file| {
        let title = match find(file) {
            Some(known) => known.title.to_string(),
            None => title_of(file),
        };
        MapEntry {
            title,
            map: Some(file.to_string_lossy().into_owned()),
        }
    }));
    maps
}

#[cfg(not(target_arch = "wasm32"))]
fn other_maps() -> Vec<PathBuf> {
    let folder = files::base_path().join("assets/a3d");
    let folders = files::list(&folder).filter(|path| path.is_dir());
    let mut maps: Vec<_> = files::list(&folder)
        .chain(folders.flat_map(|folder| files::list(&folder)))
        .collect();
    maps.retain(|path| path.extension().is_some_and(|extension| extension == "a3d"));
    maps
}

#[cfg(target_arch = "wasm32")]
fn other_maps() -> Vec<PathBuf> {
    let maps = crate::web::maps().into_iter().skip(1);
    maps.map(|map| map.map.into()).collect()
}

fn title_of(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let words = stem.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").to_ascii_uppercase()
}

/// Where the chosen map is.
pub(super) fn map_file(base: &Path, map: Option<&str>) -> PathBuf {
    let Some(map) = map else {
        let local = base.join(LOCAL_MAP);
        return if files::is_file(&local) {
            local
        } else {
            base.join(TRACKED_MAP)
        };
    };
    let candidates = ["", "assets", "assets/a3d"].map(|folder| base.join(folder).join(map));
    std::iter::once(PathBuf::from(map))
        .chain(candidates)
        .find(|path| files::is_file(path))
        .unwrap_or_else(|| PathBuf::from(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_map_is_always_there() {
        let maps = available_maps();
        assert_eq!(maps[0].title, "ORIGINAL MAP");
        assert!(map_file(&files::base_path(), None).is_file());
    }

    #[test]
    fn titles_can_be_written_in_the_large_font() {
        let title = title_of(Path::new("a/fl4131_shape-lab.a3d"));
        assert_eq!(title, "FL4131 SHAPE LAB");
    }
}
