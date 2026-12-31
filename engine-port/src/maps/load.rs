//! Loading a map with everything it needs.

use std::cell::LazyCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use asciicker_sim::a3d::{A3dError, ItemId, Map, MaterialCells, SPRITE_FOLDERS};
use asciicker_sim::catalog;
use asciicker_sim::map_data::{MapData, MapItem, PlayerStart};
use asciicker_sim::movement::{Mount, height, standing_height};
use bevy::log::{info, warn};
use serde::Deserialize;
use thiserror::Error;

use super::known::{self, map_file};
use super::trains::Trains;
use super::{CurrentMap, MapChoice, StartOptions};
use crate::asset_loader::AssetError;
use crate::asset_loader::a3d_terrain::{A3dTerrain, MatCell};
use crate::asset_loader::a3d_world::{A3dWorld, WorldInstance};
use crate::asset_loader::akm_mesh::{AkmMesh, parse_akm};
use crate::asset_loader::constants::{HEIGHT_SCALE, VISUAL_CELLS};
use crate::asset_loader::glyph_profile::{
    GlyphProfileError, admit_sprite_glyphs, load_glyph_profile,
};
use crate::asset_loader::xp_sprite::parse_xp;
use crate::files::{self, base_path};
use crate::physics::environment::MapSurroundings;
use crate::render::assembly::MeshRegistry;
use crate::render::material::Material;
use crate::render::parallel::par_fill_cells;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::terrain::RuntimeTerrain;
use crate::terrain::shadow::{LIGHT_DIR, PATCHES_PER_STEP, ShadowPass};
use crate::world::RuntimeWorld;
use crate::world::instance::InstanceId;

/// Place and view of players on maps that do not say where to start. C++ `GetDefaultGameStart`.
const DEFAULT_START: [f32; 2] = [-2.8, -73.6];
const DEFAULT_YAW: f32 = -57.4;
const DEFAULT_WATER: f32 = 55.0;

/// The material of snow does not come from the map.
const SNOW: usize = 250;

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("cannot read the map {path}: {error}")]
    Read { path: String, error: std::io::Error },
    #[error("{path} is not a map this game knows: {error}")]
    Map { path: String, error: A3dError },
    #[error("cannot read {path}: {error}")]
    WalkThrough {
        path: String,
        error: serde_json::Error,
    },
    #[error(transparent)]
    GlyphProfile(#[from] GlyphProfileError),
    #[cfg(target_arch = "wasm32")]
    #[error("{0}")]
    Download(String),
    #[error("the map could not be loaded")]
    Panicked,
}

/// How far the loading is, in files and groups of patches.
#[derive(Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        self.done.load(Ordering::Relaxed) as f32 / total.max(1) as f32
    }

    /// Something else begins.
    pub fn restart(&self) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
    }

    pub fn expect(&self, steps: usize) {
        self.total.fetch_add(steps, Ordering::Relaxed);
    }

    pub fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct LoadedMap {
    pub terrain: RuntimeTerrain,
    pub world: RuntimeWorld,
    pub materials: Vec<Material>,
    pub meshes: MeshRegistry,
    pub sprites: HashMap<String, SpriteAtlas>,
    pub trains: Trains,
    pub map: CurrentMap,
}

/// Needs no app, so that a server can use it too.
pub fn load_map(choice: &MapChoice, progress: &Progress) -> Result<LoadedMap, LoadError> {
    let (mut loaded, mut shadows) = load_without_shadows(choice, progress)?;
    while shadows.pending() > 0 {
        shadows.advance(&mut loaded.terrain, &loaded.meshes.loaded, PATCHES_PER_STEP);
        progress.step();
    }
    Ok(loaded)
}

/// The rest is for those who can not wait for the shadows.
pub fn load_without_shadows(
    choice: &MapChoice,
    progress: &Progress,
) -> Result<(LoadedMap, ShadowPass), LoadError> {
    let base = base_path();
    let path = map_file(&base, choice.map.as_deref());
    let name = || path.display().to_string();
    let bytes = files::read(&path).map_err(|error| LoadError::Read {
        path: name(),
        error,
    })?;
    let map = Map::read(&bytes).map_err(|error| LoadError::Map {
        path: name(),
        error,
    })?;
    drop(bytes);
    if !map.unread.is_empty() {
        warn!(
            "{}: the enemy generators or minimap markers are damaged and left out",
            path.display()
        );
    }

    let mut materials = materials(&map.materials);
    for (material, glyphs) in load_glyph_profile(&path, &base)? {
        materials[material as usize].extended = Some(Box::new(glyphs));
    }

    let mut terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain::from_file(map.patches));
    let instances = A3dWorld {
        format_version: map.version,
        instances: map.instances,
    };
    // Players bring blocks to every map.
    let looks = catalog::ITEMS.iter().flat_map(|item| item.looks());
    let blocks = looks.filter_map(|look| Some(format!("{}.akm", look.mesh?)));
    let blocks: Vec<_> = blocks.collect();
    let mut names = [blocks.iter().map(String::as_str).collect(), BTreeSet::new()];
    for instance in &instances.instances {
        match instance {
            WorldInstance::Mesh { mesh_id, .. } => names[0].insert(mesh_id.as_str()),
            WorldInstance::Sprite { sprite_name, .. } => names[1].insert(sprite_name.as_str()),
            WorldInstance::Item { .. } => false,
        };
    }
    let [mesh_names, sprite_names] = names;
    // Only a pack has them, which was made from the same files.
    let stored = cfg!(target_arch = "wasm32")
        .then(|| files::read(&shadow_file(&path)).ok())
        .flatten()
        .and_then(|shadows| ShadowPass::restore(&mut terrain, &shadows));
    let shadow_steps = match stored {
        Some(_) => 0,
        None => terrain.patch_count.div_ceil(PATCHES_PER_STEP),
    };
    progress.expect(mesh_names.len() + sprite_names.len() + shadow_steps);

    let mesh_folders = mesh_folders(&base, &path, choice.mesh_root.as_deref());
    let mut meshes = load_files("mesh", mesh_names, &mesh_folders, progress, read_mesh);
    let mut sprite_folders = SPRITE_FOLDERS
        .map(|folder| base.join("assets").join(folder))
        .to_vec();
    sprite_folders.push(path.with_extension("sprites"));
    let sprites = load_files(
        "sprite",
        sprite_names,
        &sprite_folders,
        progress,
        read_sprite,
    );

    let mut world = RuntimeWorld::build_from_parsed(&instances);
    world.fit_mesh_bounds(&meshes);
    world.fit_sprite_bounds(&sprites);
    // Those of a sphere too: they are where they would be if the map were flat, as in C++.
    let shadows =
        stored.unwrap_or_else(|| ShadowPass::new(&terrain, &world, &meshes, &sprites, LIGHT_DIR));
    let trains = Trains::load(&choice.trains, &path, &mesh_folders, &world, &mut meshes);

    let known = known::find(&path);
    let meshes = MeshRegistry {
        loaded: meshes,
        walk_through: walk_through(&path)?,
    };
    // Everything is read. What comes now takes the most memory.
    #[cfg(target_arch = "wasm32")]
    files::drop_pack();
    let surroundings = LazyCell::new(|| MapSurroundings::new(&terrain, &world, &meshes));
    let highest = |at, height| standing_height(&*surroundings, at, height);
    let ground = |at| highest(at, height(Mount::None));
    let start = find_start(&choice.start, map.start, &terrain, known, ground);
    let water = choice.start.water.unwrap_or(DEFAULT_WATER);
    let generators = map.generators.unwrap_or_default();
    let mut items = map_items(&world, &instances.instances);
    if let Some(known) = known {
        items.extend(known.items(&terrain));
        let kinds = catalog::STRUCTURES
            .iter()
            .map(|structure| structure.item.id)
            .chain([
                catalog::item_id::WITCH_HAT,
                catalog::item_id::WAND,
                catalog::item_id::BROOM,
            ]);
        let around = known::Surroundings {
            start: start.pos,
            yaw: start.yaw,
            water,
            terrain: &terrain,
            items: &items,
            generators: &generators,
            walled_off: known.walled_off,
        };
        let blocks = known::blocks_around(kinds, &around, |at| highest(at, known::ROOM_ABOVE));
        items.extend(blocks);
        known.style_blocks(&mut items);
    }
    drop(surroundings);
    let loaded = LoadedMap {
        materials,
        map: CurrentMap {
            path,
            geometry: map.geometry,
            start,
            water,
            markers: map.markers.unwrap_or_default(),
            data: MapData {
                items,
                enemy_generators: generators,
                player_start: Some(start),
            },
        },
        terrain,
        world,
        meshes,
        sprites,
        trains,
    };
    Ok((loaded, shadows))
}

/// Where a pack has the shadows of a map.
pub fn shadow_file(map: &Path) -> PathBuf {
    map.with_extension("shadows")
}

/// File names of the meshes that nobody bumps into. A map can name them in the file
/// `<map>.collision_passthrough.v1.json` beside it, as those of the Y92 repository.
fn walk_through(map: &Path) -> Result<HashSet<String>, LoadError> {
    #[derive(Deserialize)]
    struct List {
        meshes: HashSet<String>,
    }
    let path = map.with_extension("collision_passthrough.v1.json");
    if !files::is_file(&path) {
        return Ok(HashSet::new());
    }
    let name = || path.display().to_string();
    let bytes = files::read(&path).map_err(|error| LoadError::Read {
        path: name(),
        error,
    })?;
    let list = serde_json::from_slice(&bytes).map_err(|error| LoadError::WalkThrough {
        path: name(),
        error,
    });
    list.map(|list: List| list.meshes)
}

/// Where C++ `ResolveMeshAssetPath` looks, and the folders `<map>.meshes` and `meshes` beside the
/// map.
fn mesh_folders(base: &Path, map: &Path, active: Option<&Path>) -> Vec<PathBuf> {
    let meshes = base.join("assets/meshes");
    let active = active.map(Path::to_path_buf).or_else(|| {
        let pointer = files::read(&meshes.join("osm_runs/.active_mesh_root")).ok()?;
        let line = str::from_utf8(&pointer).ok()?.lines().next()?.trim_end();
        (!line.is_empty()).then(|| PathBuf::from(line))
    });
    let active = active.map(|folder| base.join(folder));
    let beside = map.with_file_name("meshes");
    let own = map.with_extension("meshes");
    let featured = map
        .parent()
        .is_some_and(|parent| parent.ends_with("featured"));
    let mut folders = Vec::new();
    if featured {
        folders.push(own.clone());
    }
    folders.extend(active);
    if !featured {
        folders.push(own);
    }
    folders.extend([beside, meshes.join("fixtures"), meshes]);
    folders
}

/// Read the files with these names from the first folder that has them, all at once.
fn load_files<T: Send>(
    kind: &str,
    names: BTreeSet<&str>,
    folders: &[PathBuf],
    progress: &Progress,
    read: impl Fn(&Path) -> Result<T, AssetError> + Sync,
) -> HashMap<String, T> {
    let names: Vec<_> = names.into_iter().collect();
    let mut results: Vec<_> = names.iter().map(|_| None).collect();
    par_fill_cells(&mut results, 1, |_, i| {
        let paths = folders.iter().map(|folder| folder.join(names[i]));
        let path = paths.into_iter().find(|path| files::is_file(path));
        let result = match &path {
            Some(path) => read(path),
            None => Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
        };
        progress.step();
        Some(result)
    });
    let mut loaded = HashMap::new();
    for (name, result) in names.iter().zip(results.into_iter().flatten()) {
        match result {
            Ok(file) => {
                loaded.insert(name.to_string(), file);
            }
            Err(error) => warn!("The {kind} '{name}' will not be drawn: {error}"),
        }
    }
    loaded
}

pub(super) fn read_mesh(path: &Path) -> Result<AkmMesh, AssetError> {
    parse_akm(&String::from_utf8_lossy(&files::read(path)?))
}

pub(crate) fn read_sprite(path: &Path) -> Result<SpriteAtlas, AssetError> {
    let mut sprite = parse_xp(&files::read(path)?)?;
    admit_sprite_glyphs(&mut sprite, path, &base_path())
        .map_err(|error| AssetError::Parse(error.to_string()))?;
    SpriteAtlas::from_xp(&sprite)
}

/// Materials of the map, with the snow that C++ puts in their place.
fn materials(table: &[MaterialCells]) -> Vec<Material> {
    let mut materials: Vec<_> = table.iter().copied().map(Material::from).collect();
    for (row, gl) in materials[SNOW].shade.iter_mut().zip(*b"*+. ") {
        for (shade, cell) in row.iter_mut().enumerate() {
            let level = (255.0 * (1.0 - shade as f32 / 16.0 * 0.15)) as u8;
            *cell = MatCell {
                fg: [level; 3],
                gl,
                bg: [level; 3],
                flags: 0,
            };
        }
    }
    materials
}

/// In the order of C++ `QueryWorldItems`.
fn map_items(world: &RuntimeWorld, instances: &[WorldInstance]) -> Vec<MapItem> {
    let ids = world.ids();
    let is_unknown = |id: &&InstanceId| match &instances[id.0] {
        WorldInstance::Item { item, .. } => item.definition().is_none(),
        _ => false,
    };
    let unknown = ids.iter().filter(is_unknown).count();
    if unknown > 0 {
        info!("{unknown} old items of the map are not shown: the game has none like them");
    }
    ids.into_iter()
        .filter_map(|id| match &instances[id.0] {
            WorldInstance::Item {
                item,
                pos,
                story_id,
                ..
            } => Some(MapItem {
                definition: item.definition()?,
                style: match item {
                    ItemId::Definition {
                        id: 100.., style, ..
                    } => (*style).try_into().unwrap_or(0),
                    _ => 0,
                },
                pos: *pos,
                story_id: *story_id,
            }),
            _ => None,
        })
        .collect()
}

/// Where players start: at the place of the options, else that of the map, else that of C++ or
/// the nearest to the middle of the map that is above the water. They begin on the `ground` there,
/// unless the options or the map say how high.
fn find_start(
    options: &StartOptions,
    own: Option<PlayerStart>,
    terrain: &RuntimeTerrain,
    known: Option<&known::KnownMap>,
    ground: impl FnOnce([f32; 2]) -> Option<f32>,
) -> PlayerStart {
    let [x, y, z] = options.pos;
    let is_moved = x.is_some() || y.is_some();
    let place = own.map_or(DEFAULT_START, |start| [start.pos[0], start.pos[1]]);
    let mut at = [x.unwrap_or(place[0]), y.unwrap_or(place[1])];
    if own.is_none() && !is_moved {
        let known = known.and_then(|known| known.start);
        let mut places = vec![at];
        places.extend(
            known
                .into_iter()
                .chain([[0.0; 2]])
                .chain(from_middle(terrain)),
        );
        let height = |[x, y]: [f32; 2]| terrain.interpolate_height(x as f64, y as f64);
        let water = options.water.unwrap_or(DEFAULT_WATER) as f64 / HEIGHT_SCALE as f64;
        let is_dry = |&at: &[f32; 2]| height(at).is_some_and(|height| height > water);
        let is_on_map = |&at: &[f32; 2]| height(at).is_some();
        let mut found = places.iter().copied().find(is_dry);
        found = found.or_else(|| places.iter().copied().find(is_on_map));
        at = found.unwrap_or(at);
    }
    let own_z = own.filter(|_| !is_moved).map(|start| start.pos[2]);
    let z = z.or(own_z).or_else(|| ground(at));
    PlayerStart {
        pos: [at[0], at[1], z.unwrap_or(DEFAULT_WATER)],
        yaw: options
            .yaw
            .or(known.and_then(|known| known.yaw))
            .unwrap_or(own.map_or(DEFAULT_YAW, |start| start.yaw)),
        dir: options.dir.unwrap_or(own.map_or(0.0, |start| start.dir)),
    }
}

/// The middles of all patches, those near the middle of the map first.
fn from_middle(terrain: &RuntimeTerrain) -> Vec<[f32; 2]> {
    let mut patches = Vec::with_capacity(terrain.patch_count);
    terrain.for_each_patch(|patch| patches.push([patch.x as i64, patch.y as i64]));
    let ends = [0, 1].map(|axis| {
        let along = patches.iter().map(|patch| patch[axis]);
        along.clone().min().unwrap_or(0) + along.max().unwrap_or(0)
    });
    patches.sort_by_key(|patch| (0..2).map(|i| (2 * patch[i] - ends[i]).pow(2)).sum::<i64>());
    let middle = |p: i64| (p as f32 + 0.5) * VISUAL_CELLS as f32;
    patches.into_iter().map(|patch| patch.map(middle)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_terrain::TerrainPatch as A3dPatch;
    use crate::world::instance::RuntimeInstance;
    use asciicker_sim::movement::{MoveInput, MoveState, StepWorld, step};
    use asciicker_sim::server::PICKUP_RADIUS;
    use std::collections::BTreeMap;

    fn load(map: Option<&str>, start: StartOptions) -> LoadedMap {
        load_choice(MapChoice {
            map: map.map(str::to_string),
            start,
            ..Default::default()
        })
    }

    fn load_choice(choice: MapChoice) -> LoadedMap {
        let progress = Progress::default();
        let loaded = load_map(&choice, &progress).expect("map");
        assert_eq!(progress.fraction(), 1.0);
        loaded
    }

    #[test]
    fn the_original_map_is_complete_and_starts_on_land() {
        let LoadedMap {
            terrain,
            map,
            meshes,
            ..
        } = load(None, StartOptions::default());
        assert!(meshes.loaded.contains_key("legacy_yy_block_mesh.akm"));
        assert_eq!(map.start.pos[..2], [0.0, 15.0]);
        assert_eq!(map.data.player_start, Some(map.start));
        assert_eq!(map.data.enemy_generators.len(), 26);

        let height = |pos: [f32; 3]| {
            let height = terrain.interpolate_height(pos[0] as f64, pos[1] as f64);
            height.expect("on land") * 16.0
        };
        let ground = height(map.start.pos);
        assert!(ground > map.water as f64);
        assert!((map.start.pos[2] as f64 - ground).abs() < 0.01, "not on it");
        let count = |id| map.data.items.iter().filter(|i| i.definition == id).count();
        for id in [402, 409, 410, 411, 412, 413, 417]
            .into_iter()
            .chain(420..=426)
        {
            assert!(count(id) > 0, "no item {id}");
        }
        for item in &map.data.items {
            if matches!(item.definition, 412 | 413 | 420..=426) {
                assert!((height(item.pos) - item.pos[2] as f64).abs() < 0.01);
                assert!(item.pos[2] > map.water, "{item:?} is in the water");
            }
        }
    }

    #[test]
    fn a_map_can_bring_its_own_meshes_and_say_what_blocks_no_way() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = |name: &str| folder.path().join(name);
        let base = base_path();
        std::fs::copy(map_file(&base, None), place("own.a3d")).expect("the map");
        std::fs::create_dir(place("own.meshes")).expect("a folder");
        let block = "legacy_yy_block_mesh.akm";
        let tree = "tree-1.akm";
        std::fs::copy(
            base.join("assets/meshes").join(tree),
            place("own.meshes").join(block),
        )
        .expect("a mesh");
        let load = |list: &str| {
            std::fs::write(place("own.collision_passthrough.v1.json"), list).expect("a list");
            let choice = MapChoice {
                map: Some(place("own.a3d").to_string_lossy().into_owned()),
                ..Default::default()
            };
            load_map(&choice, &Progress::default())
        };
        let trees = load(&format!(r#"{{"map_id": "own", "meshes": ["{tree}"]}}"#)).expect("a map");
        let solid = load(r#"{"map_id": "own", "meshes": []}"#).expect("a map");
        let vertices = |mesh: &str| trees.meshes.loaded[mesh].vertices.len();
        assert_eq!(vertices(block), vertices(tree), "not the mesh of the map");

        let is_tree = |instance: &&RuntimeInstance| matches!(instance, RuntimeInstance::Mesh { mesh_id, .. } if mesh_id == tree);
        let highest = |map: &LoadedMap| {
            let trees = map.world.instances.iter().filter(is_tree);
            let surroundings = MapSurroundings::new(&map.terrain, &map.world, &map.meshes);
            let above = trees.map(|instance| {
                let b = instance.bbox();
                let middle = [(b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0].map(|v| v as f32);
                standing_height(&surroundings, middle, 400.0).unwrap_or(0.0)
            });
            above.sum::<f32>()
        };
        assert!(
            highest(&trees) < highest(&solid),
            "trees still block the way"
        );
        assert!(matches!(load("[]"), Err(LoadError::WalkThrough { .. })));
    }

    #[test]
    fn every_map_has_blocks_of_all_kinds_near_the_start() {
        let is_known = |map: &known::MapEntry| {
            let file = map.map.as_ref();
            file.is_none_or(|file| known::find(Path::new(file)).is_some())
        };
        let maps = known::available_maps().into_iter().filter(is_known);
        std::thread::scope(|scope| {
            for map in maps {
                scope.spawn(move || {
                    let loaded = load_choice(MapChoice {
                        map: map.map.clone(),
                        ..Default::default()
                    });
                    let start = loaded.map.start.pos;
                    let near = |id| {
                        let items = loaded.map.data.items.iter();
                        let is_near = |item: &&MapItem| {
                            let [dx, dy] = [0, 1].map(|i| item.pos[i] - start[i]);
                            item.definition == id && dx.hypot(dy) < 120.0
                        };
                        items.filter(is_near).count()
                    };
                    keep_away(&map.title, &loaded);
                    let kinds = catalog::ITEMS.iter().filter(|item| item.block.is_some());
                    let counts: Vec<_> = kinds.map(|kind| near(kind.id)).collect();
                    let [x, y] = [start[0], start[1]].map(f64::from);
                    let ground = loaded.terrain.interpolate_height(x, y).map(|z| z * 16.0);
                    let water = loaded.map.water;
                    let title = map.title;
                    assert_eq!(
                        counts,
                        vec![6; catalog::STRUCTURES.len()],
                        "{title}: start {start:?}, ground {ground:?}, water {water}"
                    );
                });
            }
        });
    }

    /// The CP437 runtime has no layout of its own: it lays the blocks of its demo maps where this
    /// game does. `BLOCK_PILES=<runtime>/server/solo_block_piles.generated.h` writes them.
    #[test]
    #[ignore = "writes the file BLOCK_PILES"]
    fn write_block_piles_of_the_cp437_runtime() {
        const MAPS: [(&str, &str); 4] = [
            ("game_map_y8.a3d", "featured/game_map_y8.a3d"),
            ("sbu_work.a3d", "featured/sbu_work.a3d"),
            ("numabe_town/output.a3d", "numabe_town/output.a3d"),
            ("sculpture_garden.a3d", "sculpture_garden.a3d"),
        ];
        let file = std::env::var_os("BLOCK_PILES").expect("a file");
        let row = |(name, map): (&str, &str)| {
            let loaded = load_choice(MapChoice {
                map: Some(map.to_string()),
                ..Default::default()
            });
            println!("{map}: start {:?}", loaded.map.start);
            let is_block = |item: &&MapItem| {
                catalog::item(item.definition).is_some_and(|item| item.block.is_some())
                    || matches!(
                        item.definition,
                        catalog::item_id::WITCH_HAT
                            | catalog::item_id::WAND
                            | catalog::item_id::BROOM
                    )
            };
            let blocks: Vec<MapItem> = loaded.map.data.items.into_iter().collect();
            let blocks: Vec<&MapItem> = blocks.iter().filter(is_block).collect();
            let mut text = String::new();
            for pile in blocks.chunk_by(|a, b| a.definition == b.definition) {
                let MapItem {
                    definition,
                    style,
                    pos: [x, y, z],
                    ..
                } = pile[0];
                let count = pile.len();
                text += &format!(
                    "\t{{\"assets/a3d/{name}\", {definition}, {style}, {count}, {{{x:?}f, {y:?}f, {z:?}f}}}},\n"
                );
            }
            text
        };
        let rows: Vec<String> = std::thread::scope(|scope| {
            let rows = MAPS.map(|map| scope.spawn(move || row(map)));
            rows.map(|row| row.join().unwrap()).into()
        });
        let head = "// Generated by the test write_block_piles_of_the_cp437_runtime of the Rust port.\n\
            // Do not edit: both games lay the same blocks at the same places.\n\
            #pragma once\n#include <stdint.h>\n\n\
            struct SoloBlockPile\n{\n\tconst char* map_path;\n\tuint16_t item_definition_id;\n\
            \tuint16_t visual_style_id;\n\tint count;\n\tfloat pos[3];\n};\n\n\
            static constexpr SoloBlockPile kSoloBlockPiles[] = {\n";
        std::fs::write(file, format!("{head}{}}};\n", rows.concat())).expect("a file");
    }

    /// Piles are where nobody picks up something else by mistake, is attacked, or finds them half
    /// in a slope, in the water, in a wall or below a roof. They do not crowd the first view, and
    /// players get to all of them from the start.
    fn keep_away(title: &str, loaded: &LoadedMap) {
        let LoadedMap {
            terrain,
            world,
            meshes,
            map,
            ..
        } = loaded;
        let is_block = |item: &&MapItem| {
            catalog::item(item.definition).is_some_and(|item| item.block.is_some())
        };
        let surroundings = MapSurroundings::new(terrain, world, meshes);
        let walker = Walker {
            map: &surroundings,
            water: map.water,
        };
        let mut piles: Vec<&MapItem> = map.data.items.iter().filter(is_block).collect();
        piles.dedup();
        std::thread::scope(|scope| {
            for pile in &piles {
                let walker = &walker;
                scope.spawn(move || {
                    let nearest = walker.nearest_to(map.start.pos, pile.pos);
                    let what = format!("{title}, {} at {:?}", pile.definition, pile.pos);
                    assert!(nearest < PICKUP_RADIUS, "{what}: players get to {nearest}");
                });
            }
        });
        // The original map has room enough to keep all piles away from what else lies there.
        let from_items = if title == "ORIGINAL MAP" { 24.0 } else { 10.0 };
        for (i, pile) in piles.into_iter().enumerate() {
            let distance = |[x, y, _]: [f32; 3]| (pile.pos[0] - x).hypot(pile.pos[1] - y);
            let what = format!("{title}, {} at {:?}", pile.definition, pile.pos);
            let from_start = distance(map.start.pos);
            // One of them is in the first view, the others do not crowd it.
            let least = if i == 0 { 12.0 } else { 28.0 };
            assert!(from_start >= least, "{what}: {from_start} from the start");
            println!("{what}: {from_start:.0} from the start");
            assert!(
                i > 0 || from_start < 26.0,
                "{what}: {from_start} from the start"
            );
            for other in map.data.items.iter() {
                let is_same = other.definition == pile.definition;
                let from_items = if i == 0 { 10.0 } else { from_items };
                let least = if is_block(&other) { 28.0 } else { from_items };
                let distance = distance(other.pos);
                assert!(
                    is_same || distance >= least,
                    "{what}: {distance} from {other:?}"
                );
            }
            for generator in &map.data.enemy_generators {
                let distance = distance(generator.pos);
                assert!(distance >= 20.0, "{what}: {distance} from {generator:?}");
            }
            for i in 0..81 {
                let [x, y] = [pile.pos[0] - 4.0, pile.pos[1] - 4.0];
                let at = [x + (i % 9) as f32, y + (i / 9) as f32];
                let ground = terrain.interpolate_height(at[0].into(), at[1].into());
                let ground = ground.expect("on the map") as f32 * HEIGHT_SCALE as f32;
                assert!(ground > map.water, "{what} is in the water");
                assert!((ground - pile.pos[2]).abs() <= 28.0, "{what} is on a slope");
                let highest = standing_height(&surroundings, at, 240.0).expect("on the map");
                assert!(highest - ground < 8.0, "{what} is in or below a mesh");
            }
        }
    }

    /// The heights at which a line up through `[x, y]` enters and leaves a mesh or some boxes.
    fn crossings(mesh: &AkmMesh, [x, y]: [f32; 2]) -> Vec<f32> {
        let corner = |i: u32| {
            let v = &mesh.vertices[i as usize];
            [v.x, v.y, v.z]
        };
        let mut heights = Vec::new();
        for face in &mesh.faces {
            let [a, b, c] = face.indices.map(corner);
            let side =
                |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
            let sides = [side(b, c), side(c, a), side(a, b)];
            let is_hit = |s: f32| sides.iter().all(|v| v * s > 0.0);
            if is_hit(1.0) || is_hit(-1.0) {
                let area: f32 = sides.iter().sum();
                heights.push((sides[0] * a[2] + sides[1] * b[2] + sides[2] * c[2]) / area);
            }
        }
        heights.sort_by(f32::total_cmp);
        heights
    }

    /// Somebody who walks and jumps with dry feet, as in the game.
    struct Walker<'a> {
        map: &'a MapSurroundings,
        water: f32,
    }

    impl Walker<'_> {
        fn walk(&self, from: &MoveState, angle: f32, steps: u64, jump: bool) -> MoveState {
            let mut state = from.clone();
            for i in 1..=steps {
                let input = MoveInput {
                    force: [angle.cos(), angle.sin(), 0.0],
                    jump: jump && i == 1,
                    ..MoveInput::default()
                };
                let around = StepWorld {
                    map: self.map,
                    blocks: &[],
                    sphere: None,
                    water: self.water,
                    time_us: i * 15_000,
                };
                state = step(&state, &input, Mount::None, &around).0;
            }
            state
        }

        /// How near they get. Of all ways that were begun, the one that has come nearest goes on
        /// first.
        fn nearest_to(&self, start: [f32; 3], goal: [f32; 3]) -> f32 {
            let distance = |state: &MoveState| {
                let [x, y, z] = [0, 1, 2].map(|i| state.pos[i] - goal[i]);
                x.hypot(y).max(z.abs() / 24.0)
            };
            let start = MoveState::standing(start);
            let mut best = distance(&start);
            let mut seen = HashSet::new();
            let mut open: BTreeMap<i32, Vec<MoveState>> = BTreeMap::from([(0, vec![start])]);
            while let Some(mut nearest) = open.first_entry() {
                let Some(from) = nearest.get_mut().pop() else {
                    nearest.remove();
                    continue;
                };
                best = best.min(distance(&from));
                if best < PICKUP_RADIUS - 1.0 || seen.len() > 20_000 {
                    break;
                }
                for way in 0..8u8 {
                    let angle = f32::from(way) * std::f32::consts::FRAC_PI_4;
                    // They only jump where they do not get on otherwise.
                    for jump in [false, true] {
                        let mut end = self.walk(&from, angle, 12, jump);
                        for _ in 0..100 {
                            if end.is_grounded() {
                                break;
                            }
                            end = self.walk(&end, angle, 1, false);
                        }
                        let [x, y, z] = end.pos;
                        let place = [x / 2.0, y / 2.0, z / 24.0].map(|v| v.floor() as i32);
                        let is_dry = end.is_grounded() && z > self.water - 1.0;
                        if is_dry && seen.insert(place) {
                            let distance = (distance(&end) * 2.0) as i32;
                            open.entry(distance).or_default().push(end);
                            break;
                        }
                        let [dx, dy] = [0, 1].map(|i| end.pos[i] - from.pos[i]);
                        if dx.hypot(dy) > 2.0 {
                            break;
                        }
                    }
                }
            }
            best
        }
    }

    #[test]
    fn blocks_look_like_what_is_in_the_way() {
        let looks = catalog::ITEMS.iter().flat_map(|item| {
            let block = item.block.as_ref();
            block
                .into_iter()
                .flat_map(|block| item.looks().map(move |look| (block, look)))
        });
        for (block, look) in looks {
            let mesh = look.mesh.expect("a mesh");
            let path = base_path().join(format!("assets/meshes/{mesh}.akm"));
            let mesh = read_mesh(&path).expect("mesh");
            for i in 0..1024 {
                // Beside the diagonals of the faces.
                let at = [i % 32, i / 32].map(|v| v as f32 / 15.0 - 1.031);
                let at = [at[0], at[1] + 0.003];
                let mut expected: Vec<f32> = Vec::new();
                for [low, high] in block.parts {
                    if (0..2).all(|i| low[i] < at[i] && at[i] < high[i]) {
                        // A part that stands on another continues it.
                        if expected.last() == Some(&low[2]) {
                            expected.pop();
                        } else {
                            expected.push(low[2]);
                        }
                        expected.push(high[2]);
                    }
                }
                let seen = crossings(&mesh, at);
                let is_same = |(a, b): (&f32, &f32)| (a - b).abs() < 1e-4;
                assert!(
                    seen.len() == expected.len() && seen.iter().zip(&expected).all(is_same),
                    "{} at {at:?}: {seen:?} instead of {expected:?}",
                    look.mesh.unwrap_or_default()
                );
            }
        }
    }

    #[test]
    fn options_say_what_the_map_does_not() {
        let options = StartOptions {
            pos: [Some(1.0), None, None],
            yaw: Some(10.0),
            dir: None,
            water: Some(20.0),
        };
        let map = "tests/golden/a3d/minimal_1x1.a3d";
        let loaded = load(Some(map), options).map;
        assert_eq!(loaded.start.pos, [1.0, -73.6, DEFAULT_WATER], "off the map");
        assert_eq!((loaded.start.yaw, loaded.start.dir), (10.0, 0.0));
        assert_eq!(loaded.water, 20.0);

        let LoadedMap { terrain, map, .. } = load(Some(map), StartOptions::default());
        let ground = terrain.interpolate_height(0.0, 0.0).expect("land") as f32 * 16.0;
        let default = "the default is off the map";
        assert_eq!(map.start.pos, [0.0, 0.0, ground], "{default}");
    }

    #[test]
    fn players_start_above_the_water() {
        // An island of one patch in the north-east.
        let patches = (0..9).map(|i| A3dPatch {
            x: i % 3,
            y: i / 3,
            height: [[if i == 8 { 90 } else { 20 }; 5]; 5],
            visual: [[0; 8]; 8],
            diag: 0,
        });
        let terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
            patches: patches.collect(),
        });
        let start = |water| {
            let options = StartOptions {
                water: Some(water),
                ..StartOptions::default()
            };
            find_start(&options, None, &terrain, None, |_| None).pos
        };
        assert_eq!(start(55.0)[..2], [20.0, 20.0]);
        assert_eq!(start(10.0)[..2], [0.0, 0.0]);
        assert_eq!(start(99.0)[..2], [0.0, 0.0], "swimming");
    }

    #[test]
    fn options_move_the_start_of_the_map() {
        let own = PlayerStart {
            pos: [1.0, 2.0, 300.0],
            yaw: 40.0,
            dir: 50.0,
        };
        let terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
            patches: Vec::new(),
        });
        let start = |pos| {
            let options = StartOptions {
                pos,
                ..StartOptions::default()
            };
            find_start(&options, Some(own), &terrain, None, |_| Some(70.0))
        };
        assert_eq!(start([None; 3]), own);
        assert_eq!(start([None, Some(5.0), None]).pos, [1.0, 5.0, 70.0]);
        assert_eq!(start([None, None, Some(9.0)]).pos, [1.0, 2.0, 9.0]);
    }

    #[test]
    fn snow_replaces_a_material() {
        let snow = &materials(&[MaterialCells::default(); 256])[SNOW];
        assert_eq!(snow.shade[0][0].gl, b'*');
        assert_eq!(snow.shade[3][15].gl, b' ');
        assert_eq!(snow.shade[1][0].fg, [255; 3]);
        assert_eq!(snow.shade[1][15].bg, [219; 3]);
    }

    #[test]
    fn a_missing_map_is_an_error() {
        let choice = MapChoice {
            map: Some("nowhere.a3d".into()),
            ..Default::default()
        };
        let result = load_map(&choice, &Progress::default());
        assert!(matches!(result, Err(LoadError::Read { .. })));
    }
}
