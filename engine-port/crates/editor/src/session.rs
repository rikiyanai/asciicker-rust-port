//! The state of the editor around its map: tools, view, selection and what is remembered
//! between commands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use asciicker_sim::a3d::{Geometry, Instance, Map, SPRITE_FOLDERS, TerrainPatch, VISUAL_CELLS};
use asciicker_sim::map_data::{EnemyGenerator, PlayerStart};
use asciicker_sim::skins::Skins;

use crate::assets::Library;
use crate::brush::Brush;
use crate::document::{Document, FileError};
use crate::images;
use crate::math::FastRand;
use crate::placing::{MeshPlacing, SpritePlacing};
use crate::projection::Projection;
use crate::themes::Themes;
use crate::view::{self, View};
use crate::world::{self, InstId};

/// Meshes that are too large to be picked from the library.
const LEFT_OUT: [&str; 3] = ["laundry", "brick", "bridge"];
/// Height of the ground in a new session.
const START_HEIGHT: u16 = 0xA000;
/// Patches of a new session in both directions, and how many of them are water at the sides.
const START_SIZE: i32 = 16;
const START_WATER: i32 = 2;

/// Where the light comes from, and how bright the shade is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// Direction and height of the sun at noon, in degrees.
    pub yaw: f32,
    pub pitch: f32,
    /// In hours.
    pub time: f32,
    pub ambience: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            yaw: 45.0,
            pitch: 30.0,
            time: 12.0,
            ambience: 0.5,
        }
    }
}

impl Light {
    /// Where the sun is, with a length of 1.
    pub fn direction(&self) -> [f64; 3] {
        let yaw = -f64::from(self.yaw).to_radians();
        let (sin, cos) = f64::from(self.pitch).to_radians().sin_cos();
        let noon = [-yaw.sin(), -yaw.cos()];
        let dusk = [-noon[1], noon[0], 0.0];
        let highest = [noon[0] * cos, noon[1] * cos, sin];
        let axis = crate::math::cross(dusk, highest);
        let angle = (f64::from(self.time) - 12.0) * std::f64::consts::PI / 12.0;
        let turned = crate::math::rotation(axis, angle);
        crate::math::transform(&turned, highest.map(|v| v as f32))
    }
}

/// A place that scripts mark for themselves. It is not saved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub id: i32,
    pub pos: [f32; 3],
}

/// For scripts that take pictures of maps.
pub(crate) fn looks_down_at_start() -> bool {
    std::env::var_os("ASCIICKER_CAMERA_TOPDOWN").is_some_and(|value| !value.is_empty())
}

#[derive(Debug)]
pub struct Editor {
    pub document: Document,
    pub random: FastRand,
    pub path: Option<PathBuf>,
    pub view: View,
    pub light: Light,
    /// 0 clear, 1 light snow, 2 heavy snow, 3 blizzard.
    pub weather: i32,
    pub grid: f32,
    /// Draw far terrain in less detail.
    pub overview: bool,

    pub brush: Brush,
    /// Height to paint and build at.
    pub probe_height: i32,
    pub material: u8,
    pub palette: usize,
    pub themes: Themes,
    pub mesh: Option<String>,
    pub sprite: Option<String>,
    pub mesh_placing: BTreeMap<String, MeshPlacing>,
    pub sprite_placing: BTreeMap<String, SpritePlacing>,
    pub generator: EnemyGenerator,

    pub selection: BTreeSet<InstId>,
    /// The one that was picked last.
    pub picked: Option<InstId>,
    pub pins: Vec<Pin>,
    pub next_pin: i32,
    /// A map that waits to be merged into this one, with its path.
    pub merging: Option<Document>,
    pub projection: Option<Projection>,
    /// Skin for the game that runs in the editor.
    pub skin: u16,
}

impl Editor {
    /// Starts with an island of grass in water.
    pub fn new(library: Library) -> Self {
        let mut editor = Self {
            document: Document::new(library),
            random: FastRand::default(),
            path: None,
            view: View::default(),
            light: Light::default(),
            weather: 0,
            grid: 1.0,
            overview: true,
            brush: Brush::default(),
            probe_height: 0,
            material: 0,
            palette: 0,
            themes: Themes::default(),
            mesh: None,
            sprite: None,
            mesh_placing: BTreeMap::new(),
            sprite_placing: BTreeMap::new(),
            generator: EnemyGenerator {
                alive_max: 1,
                ..EnemyGenerator::default()
            },
            selection: BTreeSet::new(),
            picked: None,
            pins: Vec::new(),
            next_pin: 1,
            merging: None,
            projection: None,
            skin: Skins::built_in().requested("").profile,
        };
        editor.document.content.palettes = images::palettes(&editor.document.library);
        editor.mesh = editor.mesh_names().into_iter().next();
        editor.set_sprite(editor.sprite_names().into_iter().next());
        editor.document.set_map(&island(&mut editor.random));
        let middle = (START_SIZE * VISUAL_CELLS as i32 / 2) as f32;
        editor.view.pos = [middle, middle, START_HEIGHT.into()];
        editor
    }

    /// Forget what refers to the old map.
    fn forget_map(&mut self) {
        self.deselect();
        self.themes = Themes::default();
    }

    pub fn deselect(&mut self) {
        self.selection.clear();
        self.picked = None;
    }

    /// Start an empty map.
    pub fn clear(&mut self) {
        self.document.clear();
        let root = self.document.library.root();
        if let Some(image) = root.and_then(images::new_map) {
            self.document.add_image(&image);
            self.document.history.clear();
        }
        self.forget_map();
        self.path = None;
        self.projection = None;
    }

    pub fn load(&mut self, path: &Path) -> Result<(), FileError> {
        self.document.load(path)?;
        self.forget_map();
        self.path = Some(path.to_path_buf());
        self.projection = Projection::beside(path);
        self.look_at_start();
        Ok(())
    }

    /// Open a map to merge it into this one.
    pub fn open_other(&mut self, path: &Path) -> Result<(), FileError> {
        let root = self.document.library.root();
        let mut other = Document::new(root.map_or_else(Library::default, Library::new));
        other.load(path)?;
        self.merging = Some(other);
        Ok(())
    }

    fn look_at_start(&mut self) {
        let height = if let Some(start) = self.document.start {
            self.view.pos = start.pos;
            self.view.yaw = start.yaw;
            if looks_down_at_start() {
                self.view.pos[2] = 1300.0;
                self.view.pitch = 90.0;
                self.view.yaw = 0.0;
            }
            start.pos[2] as i32
        } else if let Some(height) = view::middle_height(&self.document, 0, 0) {
            self.view.pos[2] = height.into();
            height.into()
        } else {
            return;
        };
        self.set_probe_below(height);
    }

    /// Build a bit under a height.
    pub fn set_probe_below(&mut self, height: i32) {
        self.probe_height = (height - 0x100).max(0);
    }

    /// Save the map. Players start where the editor looks at.
    pub fn save(&mut self, path: &Path) -> Result<(), FileError> {
        self.document.content.start = Some(PlayerStart {
            pos: self.view.pos,
            yaw: self.view.yaw,
            dir: 0.0,
        });
        self.document.save(path)?;
        self.path = Some(path.to_path_buf());
        Ok(())
    }

    pub fn undo(&mut self, depth: usize) {
        self.document.undo(depth);
        self.forget_deleted();
    }

    pub fn redo(&mut self, depth: usize) {
        self.document.redo(depth);
        self.forget_deleted();
    }

    fn forget_deleted(&mut self) {
        let world = &self.document.content.world;
        self.selection.retain(|&id| world.contains(id));
        self.picked = self.picked.filter(|&id| world.contains(id));
    }

    /// The meshes of the map and then those of the library.
    pub fn mesh_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for id in self.document.world.listed_order() {
            if let Instance::Mesh { mesh_id, .. } = self.document.world.get(id)
                && seen.insert(mesh_id.clone())
            {
                names.push(mesh_id.clone());
            }
        }
        let library = self.document.library.files(&["meshes"], ".akm").into_iter();
        let is_small = |name: &String| !LEFT_OUT.iter().any(|part| name.contains(part));
        names.extend(library.filter(is_small).filter(|name| !seen.contains(name)));
        names
    }

    pub fn sprite_names(&self) -> Vec<String> {
        self.document.library.files(&SPRITE_FOLDERS, ".xp")
    }

    pub fn set_sprite(&mut self, name: Option<String>) {
        if let Some(name) = &name
            && let Some(sprite) = self.document.library.sprite(name)
        {
            let placing = self.sprite_placing.entry(name.clone());
            placing.or_insert_with(|| SpritePlacing::of(&sprite));
        }
        self.sprite = name;
    }

    /// Put something on the map and sort it into the tree.
    pub fn place(&mut self, instance: Instance) -> InstId {
        let id = self.document.add_instance(instance);
        self.document.rebuild_world();
        id
    }

    pub fn delete(&mut self, id: InstId) {
        self.document.delete_instance(id);
        self.forget_deleted();
    }

    pub fn delete_selection(&mut self) {
        self.delete_all(self.selection.iter().copied().collect());
    }

    pub fn delete_meshes(&mut self) {
        let mut ids = self.document.world.listed_order();
        ids.retain(|&id| matches!(self.document.world.get(id), Instance::Mesh { .. }));
        self.delete_all(ids);
        self.document.rebuild_world();
    }

    fn delete_all(&mut self, ids: Vec<InstId>) {
        self.document.grouped(|document| {
            for id in ids {
                document.delete_instance(id);
            }
        });
        self.forget_deleted();
    }

    /// Select what has the middle of its box in a rectangle of the screen.
    pub fn select_area(&mut self, size: [f32; 2], from: [f32; 2], to: [f32; 2]) {
        let world = &self.document.content.world;
        let [x0, y0] = [from[0].min(to[0]), from[1].min(to[1])];
        let [x1, y1] = [from[0].max(to[0]), from[1].max(to[1])];
        if x1 - x0 < 2.0 && y1 - y0 < 2.0 {
            return;
        }
        for id in world.listed_order() {
            let bbox = world.bbox(id).map(f64::from);
            let middle = [0, 2, 4].map(|i| (bbox[i] + bbox[i + 1]) * 0.5);
            let on_screen = self.view.project(size, middle);
            if on_screen.is_some_and(|[x, y]| (x0..=x1).contains(&x) && (y0..=y1).contains(&y)) {
                self.selection.insert(id);
            }
        }
    }

    /// Move all that is selected.
    pub fn move_selection(&mut self, by: [f64; 3]) {
        let ids: Vec<InstId> = self.selection.iter().copied().collect();
        self.document.grouped(|document| {
            for id in ids {
                let data = world::moved(document.world.get(id).clone(), by);
                document.change_instance(id, data);
            }
        });
    }

    pub fn place_generator(&mut self, generator: EnemyGenerator) {
        self.document
            .edit_generators(|generators| generators.insert(0, generator));
    }

    pub fn delete_generator(&mut self, index: usize) {
        self.document.edit_generators(|generators| {
            generators.remove(index);
        });
    }

    /// Raise the whole map with everything on it. With `limit` only the terrain above that
    /// height rises, or that below it sinks.
    pub fn raise(&mut self, by: i32, limit: Option<i32>) {
        self.document.grouped(|document| {
            for id in document.terrain.ids() {
                document.edit_heights(id, |heights| {
                    for height in heights.as_flattened_mut() {
                        let old = i32::from(*height);
                        if limit.is_none_or(|limit| (old >= limit) == (by > 0)) {
                            *height = (old + by).clamp(0, 0xffff) as u16;
                        }
                    }
                });
            }
            for id in document.world.listed_order() {
                let raised = world::moved(document.world.get(id).clone(), [0.0, 0.0, by.into()]);
                document.change_instance(id, raised);
            }
            document.rebuild_world();
        });
    }

    pub fn set_all_heights(&mut self, height: u16) {
        self.document.grouped(|document| {
            document.add_patch(0, 0, height);
            for id in document.terrain.ids() {
                document.edit_heights(id, |heights| {
                    heights.as_flattened_mut().fill(height);
                });
            }
        });
    }
}

/// The map that the editor starts with. C++ adds the patches in a random order, which decides
/// where the root of their tree is and with that their order in files.
fn island(random: &mut FastRand) -> Map {
    let inside = START_WATER..START_SIZE - START_WATER;
    let mut places: Vec<i32> = (0..START_SIZE * START_SIZE).collect();
    // It has filled its palettes with random colors before.
    for _ in 0..256 * 256 * 3 {
        random.draw();
    }
    let patches = (1..=START_SIZE * START_SIZE).rev().map(|left| {
        let place = (random.draw() + random.draw() * (FastRand::MAX + 1)) % left;
        let i = places.swap_remove(place as usize);
        let (x, y) = (i % START_SIZE, i / START_SIZE);
        let grass = inside.contains(&x) && inside.contains(&y);
        TerrainPatch {
            x,
            y,
            visual: [[0x100 | u16::from(grass); VISUAL_CELLS]; VISUAL_CELLS],
            height: [[START_HEIGHT; 5]; 5],
            diag: 0,
        }
    });
    Map {
        geometry: Geometry::Flat,
        patches: patches.collect(),
        materials: Vec::new(),
        version: 0,
        instances: Vec::new(),
        start: None,
        generators: None,
        markers: None,
        unread: Vec::new(),
    }
}
