//! The maps that come with the game.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use asciicker_sim::catalog;
use asciicker_sim::map_data::{EnemyGenerator, MapItem};
use asciicker_sim::server::PICKUP_RADIUS;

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
    /// Where the view looks at first, in degrees, if something hides the player from where the map
    /// says.
    pub yaw: Option<f32>,
    /// Definition and place on the ground of items that are missing in the map.
    items: &'static [(u16, [f32; 2])],
    /// `[west, east, south, north]` of ground near the start that players do not get to on foot.
    pub walled_off: &'static [[f32; 4]],
    /// How the blocks look that lie there. Players keep the look when they take, place and break
    /// them.
    block_style: u16,
}

impl KnownMap {
    /// Gives blocks without a style of their own that of the map.
    pub fn style_blocks(&self, items: &mut [MapItem]) {
        let is_block = |id| catalog::item(id).is_some_and(|item| item.block.is_some());
        let plain = |item: &&mut MapItem| matches!(item.style, 0 | catalog::STYLE_DEFAULT);
        for item in items.iter_mut().filter(plain) {
            if is_block(item.definition) {
                item.style = self.block_style;
            }
        }
    }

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
        yaw: None,
        items: &[],
        walled_off: &[],
        block_style: catalog::STYLE_DEFAULT,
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
    KnownMap {
        // The original map and more, see `scripts/import_y92_maps.py`.
        start: Some([0.0, 15.0]),
        items: NEW_ITEMS,
        ..known("castle_island.a3d", "CASTLE ISLAND")
    },
    // The CP437 runtime's Moon demo uses this Y8 map.
    KnownMap {
        block_style: catalog::STYLE_CHEESE,
        ..known("featured/game_map_y8.a3d", "MOON")
    },
    known("game_map_y8.a3d", "Y8 LOCAL"),
    KnownMap {
        start: CAMPUS_START,
        ..known("featured/sbu_work.a3d", "SBU CAMPUS")
    },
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
    KnownMap {
        // The yards south of the start.
        walled_off: &[[1667.0, 1907.0, 1439.0, 1549.0]],
        // To the north the roof of a house fills the view.
        yaw: Some(180.0),
        ..known("numabe_town/output.a3d", "NUMABE")
    },
    known("sculpture_garden.a3d", "SCULPTURE GARDEN"),
    known("statue_garden.a3d", "STATUE GARDEN"),
];

/// Half of the width that a pile covers.
const FOOTPRINT: i32 = 4;
/// How far the piles are from each other and from other things on the map. The first is so far that
/// they neither crowd a view nor what players walk to. The others are for maps without the room;
/// even then nobody picks up the wrong thing.
const DISTANCES: [(f32, f32); 4] = [
    (28.0, 24.0),
    (28.0, 16.0),
    (28.0, PICKUP_RADIUS + 4.0),
    (14.0, PICKUP_RADIUS + 4.0),
];
/// How far they are from where players appear, so that they do not crowd the first view.
const FROM_START: f32 = 28.0;
/// Except the first pile: it is in the first view, also on a phone, which shows 16 units to each side.
/// Nobody finds blocks that are nowhere to be seen.
const NEAREST: i32 = 12;
/// How much the ground below a pile may rise, in raw heights, and how far it may be from its middle,
/// so that no pile lies half in a slope.
const EVEN: f32 = 40.0;
const FROM_MIDDLE: f32 = 28.0;
/// How far the piles are from where enemies appear.
const FROM_ENEMIES: f32 = 20.0;
/// How much room is above the piles, in raw heights: for the tallest structure and somebody on it.
pub(super) const ROOM_ABOVE: f32 = 240.0;

/// What is on a map already.
pub(super) struct Surroundings<'a> {
    pub start: [f32; 3],
    /// Which way players look there, in degrees.
    pub yaw: f32,
    pub water: f32,
    pub terrain: &'a RuntimeTerrain,
    pub items: &'a [MapItem],
    pub generators: &'a [EnemyGenerator],
    pub walled_off: &'a [[f32; 4]],
}

/// Blocks to build with: a pile of each kind on open and level ground around the start, away from
/// each other and from everything else. The start may be on a roof; then they lie below.
/// `highest` says how high the ground or a mesh is that is less than [`ROOM_ABOVE`] over it.
pub(super) fn blocks_around(
    kinds: impl Iterator<Item = u16>,
    map: &Surroundings,
    highest: impl Fn([f32; 2]) -> Option<f32>,
) -> Vec<MapItem> {
    const SPACING: i32 = 2;
    /// How many spaces from the start and how much higher or lower, in raw heights. The first is
    /// enough for most maps, the others are for narrow and hilly ones.
    const REACHES: [(i32, f32); 5] = [(30, 32.0), (30, 80.0), (40, 80.0), (50, 80.0), (60, 80.0)];
    let start = map.start;
    let kinds: Vec<u16> = kinds.collect();
    let ground = |[x, y]: [f32; 2]| {
        let height = map.terrain.interpolate_height(x as f64, y as f64)?;
        Some(height as f32 * HEIGHT_SCALE as f32)
    };
    // The height of a place where a pile can lie.
    let look = |at: [f32; 2]| {
        let [x, y] = at;
        let is_inside = |&[west, east, south, north]: &[f32; 4]| {
            (west..=east).contains(&x) && (south..=north).contains(&y)
        };
        if map.walled_off.iter().any(is_inside) {
            return None;
        }
        let middle = ground(at)?;
        let across = || -FOOTPRINT..=FOOTPRINT;
        let points =
            across().flat_map(|y| across().map(move |x| [at[0] + x as f32, at[1] + y as f32]));
        let mut heights = [f32::INFINITY, f32::NEG_INFINITY];
        for point in points.clone() {
            let height = ground(point)?;
            heights = [heights[0].min(height), heights[1].max(height)];
        }
        let is_level = heights.iter().all(|h| (h - middle).abs() <= FROM_MIDDLE);
        let is_even = heights[1] - heights[0] <= EVEN && is_level && heights[0] > map.water;
        let is_open = |point| Some((highest(point)? - ground(point)?).abs() < 4.0);
        let is_free = is_even && points.clone().all(|point| is_open(point) == Some(true));
        is_free.then_some(middle)
    };
    let first = first_place(map, |at| {
        let height = look(at)?;
        (height - ground([start[0], start[1]]).unwrap_or(start[2]))
            .abs()
            .le(&32.0)
            .then_some(height)
    });
    let mut looked_at = HashMap::new();
    let level = ground([start[0], start[1]]).unwrap_or(start[2]);
    let mut lay_out = |(between, from_items): (f32, f32), (spaces, most): (i32, f32)| {
        let along = || -spaces..=spaces;
        let square = along().flat_map(|y| along().map(move |x| [x, y]));
        let distance = |[x, y]: &[i32; 2]| x * x + y * y;
        let mut circle: Vec<_> = square.filter(|at| distance(at) < spaces * spaces).collect();
        circle.sort_by_key(distance);
        let items = map.items.iter().map(|item| (item.pos, from_items));
        let enemies = map.generators.iter().map(|g| (g.pos, FROM_ENEMIES));
        let mut taken: Vec<([f32; 3], f32)> = items.chain(enemies).collect();
        taken.push((start, FROM_START));
        let mut places = Vec::from_iter(first);
        taken.extend(first.map(|pos| (pos, between)));
        for offset in circle {
            if places.len() == kinds.len() {
                break;
            }
            let at: [f32; 2] = std::array::from_fn(|i| start[i] + (offset[i] * SPACING) as f32);
            let is_apart =
                |([x, y, _], distance): &([f32; 3], f32)| (at[0] - x).hypot(at[1] - y) >= *distance;
            if !taken.iter().all(is_apart) {
                continue;
            }
            let height = *looked_at.entry(offset).or_insert_with(|| look(at));
            if let Some(height) = height.filter(|height| (height - level).abs() < most) {
                let pos = [at[0], at[1], height];
                taken.push((pos, between));
                places.push(pos);
            }
        }
        places
    };
    let layouts = DISTANCES
        .into_iter()
        .flat_map(|distances| REACHES.map(|reach| (distances, reach)));
    // The first with room for all of them, or else the one with the most.
    let mut places = Vec::new();
    for (distances, reach) in layouts {
        let found = lay_out(distances, reach);
        if found.len() > places.len() {
            places = found;
        }
        if places.len() == kinds.len() {
            break;
        }
    }
    let mut blocks = Vec::new();
    for (definition, pos) in kinds.into_iter().zip(places) {
        blocks.extend(std::iter::repeat_n(
            MapItem {
                definition,
                style: 0,
                pos,
                story_id: -1,
            },
            if catalog::item(definition).is_some_and(|item| item.block.is_some()) {
                BLOCKS_OF_A_KIND
            } else {
                1
            },
        ));
    }
    blocks
}

/// Where the first pile lies: ahead of who has just begun, or else as little beside or behind them as
/// possible.
fn first_place(map: &Surroundings, look: impl Fn([f32; 2]) -> Option<f32>) -> Option<[f32; 3]> {
    /// How far beside and before or behind them it can be to be seen. The screen shows more ground
    /// up and down than to the sides.
    const ASIDE: i32 = 13;
    const AHEAD: i32 = 22;
    let (sin, cos) = map.yaw.to_radians().sin_cos();
    let ways = (-AHEAD..=AHEAD).flat_map(|ahead| (-ASIDE..=ASIDE).map(move |aside| [aside, ahead]));
    let mut ways: Vec<[i32; 2]> = ways
        .filter(|[aside, ahead]| aside * aside + ahead * ahead >= NEAREST * NEAREST)
        .collect();
    ways.sort_by_key(|[aside, ahead]| aside.abs() + ahead.abs() + if *ahead < 0 { 20 } else { 0 });
    let items = map.items.iter().map(|item| (item.pos, PICKUP_RADIUS + 4.0));
    let enemies = map.generators.iter().map(|g| (g.pos, FROM_ENEMIES));
    let taken: Vec<([f32; 3], f32)> = items.chain(enemies).collect();
    ways.into_iter().find_map(|way| {
        let [aside, ahead] = way.map(|v| v as f32);
        let x = map.start[0] + aside * cos - ahead * sin;
        let y = map.start[1] + aside * sin + ahead * cos;
        let is_apart = |([a, b, _], distance): &([f32; 3], f32)| (x - a).hypot(y - b) >= *distance;
        let height = taken.iter().all(is_apart).then(|| look([x, y])).flatten()?;
        Some([x, y, height])
    })
}

pub(super) fn find(map: &Path) -> Option<&'static KnownMap> {
    if map.ends_with(LOCAL_MAP) {
        return KNOWN_MAPS.first();
    }
    KNOWN_MAPS.iter().find(|known| map.ends_with(known.file))
}

/// Whether a map has a title that somebody gave it.
pub fn has_title(map: &Path) -> bool {
    find(map).is_some()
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
    fn maps_for_tests_have_no_title() {
        assert!(has_title(&map_file(&files::base_path(), None)));
        assert!(has_title(Path::new("x/assets/a3d/numabe/big_map.a3d")));
        assert!(!has_title(Path::new("x/assets/a3d/numabe/minimal_1x1.a3d")));
    }

    #[test]
    fn titles_can_be_written_in_the_large_font() {
        let title = title_of(Path::new("a/fl4131_shape-lab.a3d"));
        assert_eq!(title, "FL4131 SHAPE LAB");
    }
}
