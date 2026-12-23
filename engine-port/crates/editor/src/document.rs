//! A map that is being edited.

use std::path::Path;

use asciicker_sim::a3d::{A3dError, Geometry, Instance, ItemId, Map, MinimapMarker};
use asciicker_sim::map_data::{EnemyGenerator, PlayerStart};

use crate::assets::Library;
use crate::glyphs::{PRESETS, Preset};
use crate::history::{History, Step};
use crate::materials::{self, Material, Palette};
use crate::sidecar::{self, Manifest};
use crate::terrain::{PatchId, Terrain};
use crate::world::{InstId, World};

/// Lowest version of the world section that has the start of the player.
const VERSION: u32 = 4;

/// Maps with the materials that new maps start with; the first one that is there counts.
const MATERIAL_MAPS: [&str; 3] = [
    "a3d/game_map_y8_original_game_map.a3d",
    "a3d/game_map_y8.a3d",
    "a3d/game_map_y7.a3d",
];

/// Everything that undo and redo change, and what they need for it.
#[derive(Debug, Default)]
pub struct Content {
    pub terrain: Terrain,
    pub world: World,
    pub materials: Vec<Material>,
    pub palettes: Vec<Palette>,
    pub generators: Vec<EnemyGenerator>,
    pub markers: Vec<MinimapMarker>,
    pub start: Option<PlayerStart>,
    pub library: Library,
}

#[derive(Debug, Default)]
pub struct Document {
    pub content: Content,
    pub history: History,
    geometry: Geometry,
    version: u32,
    /// The extended glyphs that materials may use.
    pub manifest: Manifest,
}

impl std::ops::Deref for Document {
    type Target = Content;

    fn deref(&self) -> &Content {
        &self.content
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Map(#[from] A3dError),
    #[error("material glyph profile: {0}")]
    Glyphs(#[from] sidecar::SidecarError),
}

impl Document {
    /// An empty map.
    pub fn new(library: Library) -> Self {
        let manifest = Manifest::of_editor(&library);
        let mut document = Self {
            content: Content {
                materials: materials::defaults(),
                library,
                ..Content::default()
            },
            history: History::default(),
            geometry: Geometry::Flat,
            version: VERSION,
            manifest,
        };
        let root = document.library.root().unwrap_or(Path::new(""));
        let found = MATERIAL_MAPS
            .iter()
            .find_map(|name| Map::read(&std::fs::read(root.join(name)).ok()?).ok());
        if let Some(map) = found {
            document.set_materials(&map);
        }
        document
    }

    fn set_materials(&mut self, map: &Map) {
        for (material, cells) in self.content.materials.iter_mut().zip(&map.materials) {
            *material = Material {
                cells: *cells,
                ..Material::default()
            };
        }
    }

    /// Forget the map, but keep materials and palettes like C++.
    pub fn clear(&mut self) {
        let old = std::mem::take(&mut self.content);
        self.content = Content {
            materials: old.materials,
            palettes: old.palettes,
            library: old.library,
            ..Content::default()
        };
        self.history.clear();
        self.geometry = Geometry::Flat;
        self.version = VERSION;
    }

    /// Replace the map with that of a file. Nothing changes if it can not be read.
    pub fn load(&mut self, path: &Path) -> Result<(), FileError> {
        let map = Map::read(&std::fs::read(path)?)?;
        let glyphs = sidecar::load(path, &self.content.library)?;
        self.set_map(&map);
        for (material, glyphs) in self.content.materials.iter_mut().zip(glyphs) {
            for (elevation, row) in glyphs.iter().enumerate() {
                for (shade, &glyph) in row.iter().enumerate() {
                    if glyph != 0 {
                        material.set_glyph(elevation, shade, glyph);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn set_map(&mut self, map: &Map) {
        self.clear();
        self.geometry = map.geometry;
        self.version = map.version.max(VERSION);
        self.set_materials(map);
        let content = &mut self.content;
        content.terrain = Terrain::load(&map.patches);
        content.start = map.start;
        content.generators = map.generators.clone().unwrap_or_default();
        content.markers = map.markers.clone().unwrap_or_default();
        for instance in &map.instances {
            let instance = modern(instance.clone());
            content.world.add(instance, &content.library);
        }
        content.world.rebuild(Some(&content.library));
    }

    /// The map as it would be saved.
    pub fn to_map(&self) -> Map {
        let terrain = &self.terrain;
        let patches = terrain
            .ids()
            .into_iter()
            .map(|id| terrain.patch(id).clone());
        let instances = self.world.saved_order().into_iter();
        Map {
            geometry: self.geometry,
            patches: patches.collect(),
            materials: self
                .materials
                .iter()
                .map(|material| material.cells)
                .collect(),
            version: self.version,
            instances: instances.map(|id| self.world.get(id).clone()).collect(),
            start: self.start,
            generators: Some(self.generators.clone()),
            markers: Some(self.markers.clone()),
            unread: Vec::new(),
        }
    }

    /// Write the map beside `path` and then put it there.
    pub fn save(&self, path: &Path) -> Result<(), FileError> {
        self.save_as(path, &self.to_map())
    }

    /// Write this map with some changes, for others than the editor.
    pub fn save_as(&self, path: &Path, map: &Map) -> Result<(), FileError> {
        replace_file(path, &map.write()?)?;
        sidecar::save(path, &self.materials)?;
        Ok(())
    }

    pub fn open_group(&mut self) {
        self.history.open_group();
    }

    pub fn close_group(&mut self) {
        self.history.close_group();
    }

    /// Do something as a single step for undo.
    pub fn grouped<T>(&mut self, edit: impl FnOnce(&mut Self) -> T) -> T {
        self.open_group();
        let result = edit(self);
        self.close_group();
        result
    }

    pub fn undo(&mut self, depth: usize) {
        self.history.undo(depth, &mut self.content);
    }

    pub fn redo(&mut self, depth: usize) {
        self.history.redo(depth, &mut self.content);
    }

    /// The diagonals that change with the heights of the patch at (x, y).
    fn diagonals_around(&self, x: i32, y: i32) -> Vec<(PatchId, u16)> {
        let near = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
        near.filter_map(|(x, y)| self.terrain.get(x, y))
            .map(|id| (id, self.terrain.patch(id).diag))
            .collect()
    }

    /// Change the heights of a patch.
    pub fn edit_heights(&mut self, id: PatchId, edit: impl FnOnce(&mut crate::terrain::Heights)) {
        let patch = self.terrain.patch(id);
        let old = patch.height;
        let mut new = old;
        edit(&mut new);
        let diagonals = self.diagonals_around(patch.x, patch.y);
        self.history.push(Step::Heights {
            id,
            heights: Box::new(old),
            diagonals,
        });
        self.content.terrain.patch_mut(id).height = new;
        self.content.terrain.update_heights(id);
    }

    /// Change the materials of a patch.
    pub fn edit_visuals(&mut self, id: PatchId, edit: impl FnOnce(&mut crate::terrain::Visuals)) {
        let visuals = Box::new(self.terrain.patch(id).visual);
        self.history.push(Step::Visuals { id, visuals });
        edit(&mut self.content.terrain.patch_mut(id).visual);
    }

    pub fn set_diagonals(&mut self, id: PatchId, diag: u16) {
        let old = self.terrain.patch(id).diag;
        self.history.push(Step::Diagonal { id, diag: old });
        self.content.terrain.patch_mut(id).diag = diag;
    }

    /// Turn the diagonal of a height cell.
    pub fn flip_diagonal(&mut self, id: PatchId, cell: usize) {
        self.set_diagonals(id, self.terrain.patch(id).diag ^ 1 << cell);
    }

    /// Add a patch; if there is one already it stays.
    pub fn add_patch(&mut self, x: i32, y: i32, z: u16) -> PatchId {
        if let Some(id) = self.terrain.get(x, y) {
            return id;
        }
        let diagonals = self.diagonals_around(x, y);
        let id = self.content.terrain.add(x, y, z);
        self.history.push(Step::Patch {
            id,
            exists: true,
            diagonals,
        });
        id
    }

    pub fn delete_patch(&mut self, id: PatchId) {
        if self.content.terrain.detach(id) {
            self.history.push(Step::Patch {
                id,
                exists: false,
                diagonals: Vec::new(),
            });
        }
    }

    /// Move the whole terrain by patches. Returns false if it would go too far away.
    pub fn move_terrain(&mut self, x: i32, y: i32) -> bool {
        let moved = self.content.terrain.translate(x, y);
        if moved {
            self.history.push(Step::Move { x: -x, y: -y });
        }
        moved
    }

    pub fn add_instance(&mut self, data: Instance) -> InstId {
        let content = &mut self.content;
        let id = content.world.add(data, &content.library);
        self.history.push(Step::Instance { id, exists: true });
        id
    }

    pub fn delete_instance(&mut self, id: InstId) {
        if self.world.contains(id) {
            self.content.world.delete(id);
            self.history.push(Step::Instance { id, exists: false });
        }
    }

    /// Put another instance in the place of one, as when it moves.
    pub fn change_instance(&mut self, id: InstId, data: Instance) {
        let content = &mut self.content;
        let old = content.world.replace(id, data, &content.library);
        self.history.push(Step::InstanceData {
            id,
            data: Box::new(old),
        });
    }

    /// Sort all instances into a new tree.
    pub fn rebuild_world(&mut self) {
        self.content.world.rebuild(None);
    }

    /// Change a material.
    pub fn edit_material(&mut self, index: usize, edit: impl FnOnce(&mut Material)) {
        let material = Box::new(self.materials[index]);
        self.history.push(Step::Material { index, material });
        edit(&mut self.content.materials[index]);
    }

    /// Change a material for the moment, without a step for undo.
    pub fn preview_material(&mut self, index: usize, material: Material) {
        self.content.materials[index] = material;
    }

    /// The first glyph of a preset that the manifest does not admit.
    pub fn missing_glyph(&self, preset: &Preset) -> Option<u32> {
        let mut glyphs = preset.glyphs.iter().copied();
        glyphs.find(|&glyph| !self.manifest.admits(glyph))
    }

    /// The glyph of code page 437 that the game shows for an extended one.
    pub fn shown_glyph(&self, glyph: u32) -> Option<u8> {
        sidecar::display_glyph(self.manifest.coverage(glyph))
    }

    /// Give a material the glyphs of a preset. Fails with the glyph that is missing, or
    /// `u32::MAX` if there is no such material or preset.
    pub fn apply_glyph_preset(&mut self, material: usize, preset: usize) -> Result<(), u32> {
        let preset = PRESETS.get(preset).ok_or(u32::MAX)?;
        if material >= self.materials.len() {
            return Err(u32::MAX);
        }
        self.missing_glyph(preset).map_or(Ok(()), Err)?;
        self.edit_material(material, |material| material.set_glyphs(preset.glyphs));
        Ok(())
    }

    pub fn edit_palette(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut crate::materials::PaletteColors),
    ) {
        let colors = Box::new(self.palettes[index].colors);
        self.history.push(Step::Palette { index, colors });
        edit(&mut self.content.palettes[index].colors);
    }

    pub fn edit_generators(&mut self, edit: impl FnOnce(&mut Vec<EnemyGenerator>)) {
        let generators = self.generators.clone();
        self.history.push(Step::Generators(generators));
        edit(&mut self.content.generators);
    }

    pub fn edit_markers(&mut self, edit: impl FnOnce(&mut Vec<MinimapMarker>)) {
        self.history.push(Step::Markers(self.markers.clone()));
        edit(&mut self.content.markers);
    }
}

/// Items as they are in maps of today.
fn modern(mut instance: Instance) -> Instance {
    if let Instance::Item { item, .. } = &mut instance
        && let ItemId::Old(id) = *item
    {
        *item = ItemId::Definition {
            id,
            style: 0,
            kind: 0,
        };
    }
    instance
}

/// Write a temporary file and then move it to `path`, so that a failure keeps the old one.
pub fn replace_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let result = std::fs::write(&temporary, data).and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        // Fails if it was never there.
        let _ = std::fs::remove_file(&temporary);
    }
    result
}
