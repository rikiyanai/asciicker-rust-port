//! The maps that come with the game.

use std::path::{Path, PathBuf};

use asciicker_sim::catalog;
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

/// The original map is older than mounts.
const NEW_ITEMS: &[(u16, [f32; 2])] = &[(412, [14.0, 6.0]), (413, [-14.0, 6.0])];

/// How many blocks of each kind lie around the start of every map that comes with the game. None
/// of the maps has any itself.
const BLOCKS_OF_A_KIND: usize = 6;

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

/// Blocks to build with: a pile of each kind, on open and level ground around the `start`.
/// The start may be on a roof; then they lie below.
/// `standing_height` says where a player would stand, on a mesh or on the ground.
pub(super) fn blocks_around(
    start: [f32; 3],
    water: f32,
    terrain: &RuntimeTerrain,
    standing_height: impl Fn([f32; 2]) -> Option<f32>,
) -> Vec<MapItem> {
    const SPACING: i32 = 4;
    const MOST_SPACES: i32 = 15;
    /// From where players appear and between the piles, so that none hides the others.
    const LEAST_DISTANCE: f32 = 14.0;
    /// In raw heights.
    const LEVEL: f32 = 32.0;
    let kinds = catalog::ITEMS.iter().filter(|item| item.block.is_some());
    let along = || -MOST_SPACES..=MOST_SPACES;
    let mut offsets: Vec<[i32; 2]> = along().flat_map(|y| along().map(move |x| [x, y])).collect();
    offsets.sort_by_key(|[x, y]| x * x + y * y);
    let ground = |[x, y]: [f32; 2]| {
        let height = terrain.interpolate_height(x as f64, y as f64)?;
        Some(height as f32 * HEIGHT_SCALE as f32)
    };
    let level = ground([start[0], start[1]]).unwrap_or(start[2]);
    let mut taken = vec![[start[0], start[1]]];
    let mut places = offsets.into_iter().filter_map(|offset| {
        let [dx, dy] = offset.map(|v| (v * SPACING) as f32);
        let at = [start[0] + dx, start[1] + dy];
        let is_apart = |[x, y]: &[f32; 2]| (at[0] - x).hypot(at[1] - y) >= LEAST_DISTANCE;
        if !taken.iter().all(is_apart) {
            return None;
        }
        let ground = ground(at)?;
        let is_open = standing_height(at).is_some_and(|height| (height - ground).abs() < 4.0);
        if ground <= water || (ground - level).abs() >= LEVEL || !is_open {
            return None;
        }
        taken.push(at);
        Some([at[0], at[1], ground])
    });
    let mut blocks = Vec::new();
    for item in kinds {
        let Some(pos) = places.next() else {
            break;
        };
        blocks.extend(std::iter::repeat_n(
            MapItem {
                definition: item.id,
                style: 0,
                pos,
                story_id: -1,
            },
            BLOCKS_OF_A_KIND,
        ));
    }
    blocks
}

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

/// What a server tells others about the map that it plays: the path from `assets` on, or the name
/// of a file elsewhere.
pub fn shared_name(file: &Path) -> String {
    if file.ends_with(LOCAL_MAP) || file.ends_with(TRACKED_MAP.trim_start_matches("../")) {
        return LOCAL_MAP.to_string();
    }
    let base = files::base_path();
    let inside = file.strip_prefix(&base).ok();
    let name = inside.or_else(|| file.file_name().map(Path::new));
    name.unwrap_or(file).to_string_lossy().replace('\\', "/")
}

/// The choice that gives the map with a name from [`shared_name`], if it is installed here.
/// `current` is the choice so far, which may be a file that no menu shows.
pub fn find_shared(name: &str, current: &Option<String>) -> Option<Option<String>> {
    if name == LOCAL_MAP {
        return Some(None);
    }
    let is_it = |map: &&Option<String>| {
        let map = map.as_ref().map(Path::new);
        map.is_some_and(|map| !name.is_empty() && map.ends_with(name))
    };
    let maps = available_maps();
    let mut choices = std::iter::once(current).chain(maps.iter().map(|entry| &entry.map));
    choices.find(is_it).cloned()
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
    fn everybody_finds_the_map_that_a_server_names() {
        for entry in available_maps() {
            let file = map_file(&files::base_path(), entry.map.as_deref());
            let name = shared_name(&file);
            assert!(name.starts_with("assets/"), "{name}");
            assert!(!name.contains('\\'), "{name}");
            assert_eq!(find_shared(&name, &None), Some(entry.map), "{name}");
        }
        // Files elsewhere are known by their names, if they are chosen here as well.
        let elsewhere = Path::new("elsewhere/mine.a3d");
        assert_eq!(shared_name(elsewhere), "mine.a3d");
        let mine = Some("other/mine.a3d".to_string());
        assert_eq!(find_shared("mine.a3d", &mine), Some(mine));
        assert_eq!(find_shared("mine.a3d", &None), None);
        assert_eq!(find_shared("", &None), None);
    }

    #[test]
    fn titles_can_be_written_in_the_large_font() {
        let title = title_of(Path::new("a/fl4131_shape-lab.a3d"));
        assert_eq!(title, "FL4131 SHAPE LAB");
    }
}
