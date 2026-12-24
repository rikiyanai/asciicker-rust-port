//! The map of the editor and the pictures of its panels, drawn by the renderer of the game.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use asciicker_editor::assets::Library;
use asciicker_editor::canvas::Cell;
use asciicker_editor::document::Document;
use asciicker_editor::materials;
use asciicker_editor::math::{HEIGHT_SCALE, Matrix, inverse};
use asciicker_editor::merge;
use asciicker_editor::overlay::{Place, Shading};
use asciicker_editor::session::Editor;
use asciicker_editor::terrain::{Heights, Visuals};
use asciicker_editor::tools::{GENERATOR_SPRITE, Hover};
use asciicker_editor::view::View;
use asciicker_editor::workbench::{Picture, Subject, Workbench};
use asciicker_engine::asset_loader::a3d_terrain::{A3dTerrain, TerrainPatch};
use asciicker_engine::asset_loader::a3d_world::{A3dWorld, WorldInstance};
use asciicker_engine::asset_loader::akm_mesh::parse_akm;
use asciicker_engine::asset_loader::glyph_profile::{ExtendedGlyph, admit_sprite_glyphs};
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::WaterConfig;
use asciicker_engine::render::assembly::{MeshRegistry, RuntimeMaterials};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::debug_cells::RenderDebugGrid;
use asciicker_engine::render::extended_cells::ExtendedCells;
use asciicker_engine::render::material::Material;
use asciicker_engine::render::pipeline::{PipelineTiming, render_pipeline_system};
use asciicker_engine::render::sample_buffer::{Sample, SampleBuffer};
use asciicker_engine::render::shape_vector::{
    ShapeVectorAlphabetRegistry, ShapeVectorConfig, ShapeVectorFrameStats, ShapeVectorMode,
};
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::terrain::patch_runtime::RuntimePatch;
use asciicker_engine::terrain::quadtree::QuadNode;
use asciicker_engine::terrain::shadow::update_terrain_dark;
use asciicker_engine::ui::UiCells;
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::a3d::{HEIGHT_CELLS, Instance, VISUAL_CELLS};
use asciicker_sim::appearance::Appearance;
use asciicker_sim::catalog::{self, kind};
use asciicker_sim::skins::Skins;
use bevy::ecs::system::SystemId;
use bevy::prelude::*;

/// The bit of a cell of the terrain that raises it.
const ELEVATED: u16 = 1 << 15;
/// Water in the picture for scripts, which is that of the game.
const WATER: f32 = 55.0;
/// Size of a cell in pixels for pictures in the panels, which are not magnified.
const PICTURE_CELL: f32 = 10.0;

/// What is drawn: a map, or something small for a panel.
#[derive(Default)]
struct Stage {
    terrain: RuntimeTerrain,
    world: RuntimeWorld,
}

/// This map with the one that is about to be merged into it.
struct Merged {
    document: Document,
    terrain: u64,
    world: u64,
    other: u64,
    offset: [i32; 2],
}

/// The parts of `render_pipeline_system` and what they have drawn last.
pub struct Scene {
    world: World,
    draw: SystemId,
    map: Stage,
    /// The revisions that `map` shows, and which map it was.
    terrain: u64,
    first_terrain: u64,
    instances: u64,
    sprites: u64,
    /// Patches that look as the tool would make them.
    is_preview: bool,
    merged: Option<Merged>,
    /// Files that are not there or are damaged.
    missing: HashSet<String>,
}

impl Default for Scene {
    fn default() -> Self {
        let mut world = World::new();
        world.insert_resource(RenderConfig::default());
        world.init_resource::<SampleBuffer>();
        world.init_resource::<AsciiCellGrid>();
        world.init_resource::<GameCamera>();
        world.init_resource::<PipelineTiming>();
        world.init_resource::<MeshRegistry>();
        world.init_resource::<SpriteQueue>();
        world.init_resource::<SpriteRegistry>();
        world.init_resource::<ExtendedCells>();
        world.init_resource::<RenderDebugGrid>();
        world.init_resource::<ShapeVectorAlphabetRegistry>();
        world.init_resource::<ShapeVectorFrameStats>();
        world.init_resource::<RuntimeTerrain>();
        world.init_resource::<RuntimeWorld>();
        world.init_resource::<UiCells>();
        world.insert_resource(RuntimeMaterials(Vec::new()));
        world.insert_resource(WaterConfig {
            water_z: f32::NEG_INFINITY,
            ripple_time: 0.0,
        });
        // One wants to see the glyphs that the materials have.
        world.insert_resource(ShapeVectorConfig {
            mode: ShapeVectorMode::OriginalOnly,
            ..default()
        });
        let draw = world.register_system(render_pipeline_system);
        Self {
            world,
            draw,
            map: Stage::default(),
            terrain: 0,
            first_terrain: 0,
            instances: 0,
            sprites: 0,
            is_preview: false,
            merged: None,
            missing: HashSet::new(),
        }
    }
}

impl Scene {
    /// Draw the map and all pictures that the panels want. `size` is in cells, `cell` in pixels.
    /// The cells are by rows, from the top.
    pub fn show(&mut self, bench: &mut Workbench, size: [i32; 2], cell: [i32; 2]) -> Vec<Cell> {
        self.prepare(bench);
        let mut pictures = Vec::new();
        for (subject, size) in std::mem::take(&mut bench.wanted) {
            let is_known = |known: &Picture| known.subject == subject && known.size == size;
            let is_new = !pictures.iter().any(is_known);
            if is_new && size[0] > 0 && size[1] > 0 {
                let cells = self.picture(bench, &subject, size);
                pictures.push(Picture {
                    subject,
                    size,
                    cells,
                });
            }
        }
        bench.pictures = pictures;
        self.draw_map(bench, size, cell);
        let mut cells = self.cells();
        self.adjust(bench, &mut cells);
        self.shade(&Shading::new(bench), &mut cells, size[0] as usize);
        cells
    }

    /// The map without the marks of the tools. The grid is as weak as in captures of C++.
    pub fn show_clean(
        &mut self,
        bench: &mut Workbench,
        size: [i32; 2],
        cell: [i32; 2],
    ) -> Vec<Cell> {
        const GRID: f32 = 0.2;
        let hover = std::mem::take(&mut bench.hover);
        let grid = std::mem::replace(&mut bench.editor.grid, GRID);
        self.prepare(bench);
        self.draw_map(bench, size, cell);
        let mut cells = self.cells();
        self.adjust(bench, &mut cells);
        self.shade(&Shading::new(bench), &mut cells, size[0] as usize);
        bench.hover = hover;
        bench.editor.grid = grid;
        cells
    }

    /// The map as the game shows it from the place of the view: glyph, foreground and
    /// background of each cell as numbers of the palette, the bottom row first.
    pub fn game_cells(&mut self, editor: &Editor, size: [usize; 2]) -> Vec<[u8; 3]> {
        self.follow(editor, &Hover::default());
        self.set_materials(&editor.document, |_, shade| shade);
        let [w, h] = size.map(|v| v as i32);
        let mut camera = GameCamera {
            pos: editor.view.pos,
            yaw: editor.view.yaw,
            perspective: true,
            // Brighter than in the game, whose light has a length of 1.
            light_dir: [1.0; 3],
            light_ambient: 1.0,
            ..default()
        };
        let [dw, dh] = [w, h].map(|v| f64::from(2 * v + 4));
        camera.update(dw, dh);
        camera.extract_frustum_planes(dw, dh);
        let mut map = std::mem::take(&mut self.map);
        self.world.resource_mut::<WaterConfig>().water_z = WATER;
        self.draw(&mut map, camera, [w, h], Vec::new());
        self.world.resource_mut::<WaterConfig>().water_z = f32::NEG_INFINITY;
        self.map = map;
        let cells = self.world.resource::<UiCells>().cells().iter();
        cells.map(|cell| [cell.gl, cell.fg, cell.bk]).collect()
    }

    /// Give everything on the map a shadow. The light has to be above the ground.
    pub fn cast_shadows(&mut self, editor: &Editor) -> bool {
        self.follow(editor, &Hover::default());
        let light = editor.light.direction();
        if light[2] <= 0.0 {
            return false;
        }
        let meshes = &self.world.resource::<MeshRegistry>().loaded;
        let sprites = &self.world.resource::<SpriteRegistry>().loaded;
        let Stage { terrain, world } = &mut self.map;
        update_terrain_dark(terrain, world, meshes, sprites, light, || {});
        true
    }

    /// The map as the renderer has it.
    pub fn runtime(&self) -> (&RuntimeTerrain, &RuntimeWorld, &MeshRegistry) {
        let meshes = self.world.resource::<MeshRegistry>();
        (&self.map.terrain, &self.map.world, meshes)
    }

    fn prepare(&mut self, bench: &Workbench) {
        self.follow(&bench.editor, &bench.hover);
        let display = bench.display;
        self.set_materials(&bench.editor.document, |elevation, shade| {
            display.shade(elevation, shade)
        });
    }

    /// Take over what has changed on the map.
    pub fn follow(&mut self, editor: &Editor, hover: &Hover) {
        self.follow_merge(editor);
        let merged = self.merged.take();
        let document = match &merged {
            Some(merged) => &merged.document,
            None => &editor.document,
        };
        let library = &editor.document.library;
        if self.sprites != library.revision {
            self.sprites = library.revision;
            self.world.resource_mut::<SpriteRegistry>().loaded.clear();
            self.missing.clear();
            self.instances = 0;
        }
        self.follow_terrain(document, &editor.document, hover);
        if self.instances != document.world.revision {
            self.instances = document.world.revision;
            let ids = document.world.listed_order().into_iter();
            let instances = A3dWorld {
                format_version: 0,
                instances: ids.map(|id| document.world.get(id).clone()).collect(),
            };
            self.load_for(library, &instances.instances);
            let mut world = RuntimeWorld::build_from_parsed(&instances);
            world.fit_mesh_bounds(&self.world.resource::<MeshRegistry>().loaded);
            world.fit_sprite_bounds(&self.world.resource::<SpriteRegistry>().loaded);
            self.map.world = world;
        }
        self.map.world.trains.clear();
        if let Some(instance @ Instance::Mesh { .. }) = &hover.instance {
            self.load_for(library, std::slice::from_ref(instance));
            let mut mesh = RuntimeInstance::from_world_instance(instance);
            if let RuntimeInstance::Mesh { mesh_id, .. } = &mesh
                && let Some(shape) = self.world.resource::<MeshRegistry>().loaded.get(mesh_id)
            {
                mesh.fit_bbox(shape);
                self.map.world.trains.push(mesh);
            }
        }
        self.merged = merged;
    }

    fn follow_merge(&mut self, editor: &Editor) {
        let Some(other) = &editor.merging else {
            self.merged = None;
            return;
        };
        let offset = merge::offset(&editor.view);
        let document = &editor.document;
        let revisions = [
            document.terrain.revision,
            document.world.revision,
            other.terrain.first_revision,
        ];
        let known = self.merged.take().filter(|known| {
            [known.terrain, known.world, known.other] == revisions && known.offset == offset
        });
        self.merged = known.or_else(|| {
            let library = document.library.root();
            let mut both = Document::new(library.map_or_else(Library::default, Library::new));
            both.set_map(&document.to_map());
            both.merge(other, offset);
            both.history.clear();
            let [terrain, world, other] = revisions;
            Some(Merged {
                document: both,
                terrain,
                world,
                other,
                offset,
            })
        });
    }

    /// `edited` is the map that the changes of `hover` belong to.
    fn follow_terrain(&mut self, document: &Document, edited: &Document, hover: &Hover) {
        let from = &document.terrain;
        let is_preview = !hover.heights.is_empty() || !hover.visuals.is_empty();
        if self.terrain == from.revision && !is_preview && !self.is_preview {
            return;
        }
        let mut changes: HashMap<[i32; 2], (Option<Heights>, Option<Visuals>)> = HashMap::new();
        let place = |id| {
            let patch = edited.terrain.patch(id);
            [patch.x, patch.y]
        };
        for &(id, heights) in &hover.heights {
            changes.entry(place(id)).or_default().0 = Some(heights);
        }
        for &(id, visuals) in &hover.visuals {
            changes.entry(place(id)).or_default().1 = Some(visuals);
        }
        let to = &mut self.map.terrain;
        let mut is_complete = to.patch_count == from.len();
        if is_complete && let Some(root) = &mut to.root {
            update(root, &mut |patch| {
                let Some(id) = from.get(patch.x, patch.y) else {
                    is_complete = false;
                    return;
                };
                let source = from.patch(id);
                let change = changes.get(&[patch.x, patch.y]);
                let (heights, visuals) = change.copied().unwrap_or_default();
                let heights = heights.unwrap_or(source.height);
                if patch.height != heights {
                    patch.height = heights;
                    let sorted = heights.as_flattened().iter();
                    patch.lo = *sorted.clone().min().expect("a patch has heights");
                    patch.hi = *sorted.max().expect("a patch has heights");
                }
                patch.visual = visuals.unwrap_or(source.visual);
                patch.diag = source.diag;
            });
        }
        if !is_complete {
            let mut shadows = HashMap::new();
            if self.first_terrain == from.first_revision {
                to.for_each_patch(|patch| {
                    if patch.dark != 0 {
                        shadows.insert([patch.x, patch.y], patch.dark);
                    }
                });
            }
            let patches = from.ids().into_iter().map(|id| {
                let mut patch = from.patch(id).clone();
                if let Some((heights, visuals)) = changes.get(&[patch.x, patch.y]) {
                    patch.height = heights.unwrap_or(patch.height);
                    patch.visual = visuals.unwrap_or(patch.visual);
                }
                patch
            });
            *to = runtime_terrain(patches.collect());
            to.for_each_patch_mut(|patch| {
                patch.dark = shadows.get(&[patch.x, patch.y]).copied().unwrap_or(0);
            });
        }
        self.terrain = from.revision;
        self.first_terrain = from.first_revision;
        self.is_preview = is_preview;
    }

    /// Load the files that these instances need and that are not known yet.
    fn load_for(&mut self, library: &Library, instances: &[WorldInstance]) {
        for instance in instances {
            match instance {
                WorldInstance::Mesh { mesh_id, .. } => self.load_mesh(library, mesh_id),
                WorldInstance::Sprite { sprite_name, .. } => {
                    self.load_sprite(library, sprite_name);
                }
                WorldInstance::Item { item, .. } => {
                    let item = item.definition().and_then(catalog::item);
                    if let Some(item) = item {
                        self.load_sprite(library, item.sprite);
                    }
                }
            }
        }
    }

    fn load_mesh(&mut self, library: &Library, name: &str) {
        let meshes = &mut self.world.resource_mut::<MeshRegistry>().loaded;
        if meshes.contains_key(name) || self.missing.contains(name) {
            return;
        }
        let bytes = library
            .mesh_path(name)
            .and_then(|path| std::fs::read(path).ok());
        match bytes.map(|bytes| parse_akm(&String::from_utf8_lossy(&bytes))) {
            Some(Ok(mesh)) => {
                meshes.insert(name.to_string(), mesh);
            }
            _ => {
                self.missing.insert(name.to_string());
            }
        }
    }

    fn load_sprite(&mut self, library: &Library, name: &str) -> Option<&SpriteAtlas> {
        let sprites = &mut self.world.resource_mut::<SpriteRegistry>().loaded;
        if !sprites.contains_key(name) && !self.missing.contains(name) {
            match read_sprite(library, name) {
                Some(sprite) => {
                    sprites.insert(name.to_string(), sprite);
                }
                None => {
                    self.missing.insert(name.to_string());
                }
            }
        }
        self.world.resource::<SpriteRegistry>().loaded.get(name)
    }

    fn set_materials(&mut self, document: &Document, shown: impl Fn(usize, usize) -> usize) {
        let materials = document.materials.iter().map(|from| {
            let mut to = Material::default();
            for (elevation, row) in to.shade.iter_mut().enumerate() {
                for (shade, cell) in row.iter_mut().enumerate() {
                    *cell = from.cells[elevation][shown(elevation, shade)];
                }
            }
            if from.extended_count() > 0 {
                to.extended = Some(Box::new(std::array::from_fn(|elevation| {
                    std::array::from_fn(|shade| {
                        let id = from.extended[elevation][shown(elevation, shade)];
                        let coverage = document.manifest.coverage(id);
                        (id != 0).then_some(ExtendedGlyph { id, coverage })
                    })
                })));
            }
            to
        });
        self.world.resource_mut::<RuntimeMaterials>().0 = materials.collect();
    }

    fn draw_map(&mut self, bench: &mut Workbench, size: [i32; 2], cell: [i32; 2]) {
        let editor = &bench.editor;
        let mut camera = camera(&editor.view, size, cell);
        camera.light_dir = editor.light.direction().map(|v| v as f32);
        camera.light_ambient = editor.light.ambience;
        let sprites = self.sprites(bench);
        let mut map = std::mem::take(&mut self.map);
        bench.stats.patches = 0;
        map.terrain
            .query_visible(&camera.frustum_planes, |_| bench.stats.patches += 1);
        let visible = map.world.query_visible(&camera.frustum_planes);
        let is_mesh =
            |instance: &&&RuntimeInstance| matches!(instance, RuntimeInstance::Mesh { .. });
        bench.stats.meshes = visible.iter().filter(is_mesh).count();
        self.draw(&mut map, camera, size, sprites);
        self.map = map;
        let timing = self.world.resource::<PipelineTiming>();
        bench.stats.render_time = std::time::Duration::from_micros(timing.total_us);
    }

    /// What the renderer does not draw as a part of the map: items, generators, marks of
    /// scripts and the thing that would be placed.
    fn sprites(&mut self, bench: &Workbench) -> Vec<SpriteRenderEntry> {
        let editor = &bench.editor;
        let library = &editor.document.library;
        self.load_sprite(library, GENERATOR_SPRITE);
        let mut sprites = Vec::new();
        let mut push = |name: &str, pos, yaw, anim: i32, frame: i32| {
            sprites.push(SpriteRenderEntry {
                sprite_name: name.to_string(),
                pos,
                yaw,
                anim: anim.max(0) as usize,
                frame: frame.max(0) as usize,
                ..default()
            });
        };
        let mut push_item = |instance: &RuntimeInstance| {
            if let RuntimeInstance::Item { item, pos, yaw, .. } = instance
                && let Some(item) = item.definition().and_then(catalog::item)
            {
                push(item.sprite, *pos, *yaw, 0, 0);
            }
        };
        self.map.world.instances.iter().for_each(&mut push_item);
        match &bench.hover.instance {
            Some(Instance::Sprite {
                sprite_name,
                pos,
                yaw,
                anim,
                frame,
                ..
            }) => push(sprite_name, *pos, *yaw, *anim, *frame),
            Some(item @ Instance::Item { .. }) => {
                push_item(&RuntimeInstance::from_world_instance(item));
            }
            _ => {}
        }
        for (index, generator) in editor.document.generators.iter().enumerate() {
            let is_target = bench.hover.target_generator == Some(index);
            push(GENERATOR_SPRITE, generator.pos, 0.0, 0, is_target.into());
        }
        let marks = editor.pins.iter().map(|pin| pin.pos);
        for pos in marks.chain(bench.hover.generator) {
            push(GENERATOR_SPRITE, pos, 0.0, 0, 0);
        }
        if let Some(instance) = &bench.hover.instance {
            self.load_for(library, std::slice::from_ref(instance));
        }
        sprites
    }

    fn picture(&mut self, bench: &Workbench, subject: &Subject, size: [i32; 2]) -> Vec<Cell> {
        let library = &bench.editor.document.library;
        let mut stage = Stage::default();
        let mut view = View::default();
        let mut sprites = Vec::new();
        match subject {
            Subject::Mesh(name) => {
                self.load_mesh(library, name);
                let Some(mesh) = library.mesh(name) else {
                    return Vec::new();
                };
                let scale = f64::from(HEIGHT_SCALE);
                #[rustfmt::skip]
                let tm = [
                    1.0, 0.0, 0.0, 0.0,
                    0.0, 1.0, 0.0, 0.0,
                    0.0, 0.0, scale, 0.0,
                    0.0, 0.0, 0.0, 1.0,
                ];
                stage.world.trains.push(RuntimeInstance::Mesh {
                    mesh_id: name.clone(),
                    inst_name: String::new(),
                    tm,
                    bbox: [f64::MIN, f64::MAX, f64::MIN, f64::MAX, f64::MIN, f64::MAX],
                    flags: 0,
                });
                let mut low = [f32::MAX; 3];
                let mut high = [f32::MIN; 3];
                for vertex in &mesh.vertices {
                    for i in 0..3 {
                        low[i] = low[i].min(vertex.pos[i]);
                        high[i] = high[i].max(vertex.pos[i]);
                    }
                }
                let extent = [0, 1, 2].map(|i| high[i] - low[i]);
                let across = extent[0].hypot(extent[1]).max(0.1);
                let up = (across * 0.5 + extent[2] * 0.87).max(0.1);
                let [w, h] = size.map(|v| v as f32 * PICTURE_CELL);
                view.pos = [0, 1, 2].map(|i| (low[i] + high[i]) * 0.5);
                view.pos[2] *= HEIGHT_SCALE as f32;
                view.zoom = (w / across).min(h / up) * 0.9;
            }
            Subject::Terrain(material) => {
                stage.terrain = runtime_terrain(sample_terrain(*material));
                view.pos[2] = 2.0 * SAMPLE_HEIGHT;
                view.zoom = PICTURE_CELL * 0.9;
            }
            Subject::Sprite {
                name,
                anim,
                frame,
                yaw,
            } => {
                if let Some(sprite) = self.load_sprite(library, name) {
                    view.pos[2] = middle_of(sprite);
                }
                sprites.push(SpriteRenderEntry {
                    sprite_name: name.clone(),
                    pos: [0.0; 3],
                    yaw: *yaw + view.yaw,
                    anim: (*anim).max(0) as usize,
                    frame: (*frame).max(0) as usize,
                    ..default()
                });
            }
            Subject::Skin(profile) => {
                let Some(name) = skin_sheet(*profile) else {
                    return Vec::new();
                };
                if let Some(sprite) = self.load_sprite(library, &name) {
                    view.pos[2] = middle_of(sprite);
                }
                sprites.push(SpriteRenderEntry {
                    sprite_name: name,
                    pos: [0.0; 3],
                    yaw: view.yaw,
                    anim: 0,
                    frame: 0,
                    ..default()
                });
            }
        }
        let mut camera = camera(&view, size, [PICTURE_CELL as i32; 2]);
        let light = bench.editor.light;
        camera.light_dir = light.direction().map(|v| v as f32);
        camera.light_ambient = light.ambience;
        self.draw(&mut stage, camera, size, sprites);
        let mut cells = self.cells();
        self.adjust(bench, &mut cells);
        cells
    }

    fn draw(
        &mut self,
        stage: &mut Stage,
        camera: GameCamera,
        [w, h]: [i32; 2],
        sprites: Vec<SpriteRenderEntry>,
    ) {
        let world = &mut self.world;
        let size = [w, h].map(|v| v.max(1) as u32);
        let mut grid = world.resource_mut::<AsciiCellGrid>();
        if [grid.width, grid.height] != size {
            *grid = AsciiCellGrid::new(size[0], size[1]);
        }
        world.insert_resource(camera);
        let mut queue = world.resource_mut::<SpriteQueue>();
        queue.clear();
        sprites.into_iter().for_each(|sprite| queue.push(sprite));
        exchange(world, stage);
        world.run_system(self.draw).expect("the renderer runs");
        exchange(world, stage);
    }

    /// The cells that were drawn last, by rows from the top.
    fn cells(&self) -> Vec<Cell> {
        let grid = self.world.resource::<AsciiCellGrid>();
        let mut cells = from_grid(grid);
        let [w, h] = [grid.width, grid.height].map(|v| v as usize);
        let extended = self.world.resource::<ExtendedCells>();
        for (index, id) in extended.visible(grid) {
            cells[(h - 1 - index / w) * w + index % w].glyph = id;
        }
        cells
    }

    /// Change the colors as the display is set.
    fn adjust(&self, bench: &Workbench, cells: &mut [Cell]) {
        let palettes = &bench.editor.document.palettes;
        let palette = palettes.get(bench.editor.palette);
        let mut known = HashMap::new();
        for cell in cells {
            if let Some(palette) = palette.filter(|_| bench.display.palettized) {
                for color in std::iter::once(&mut cell.fg).chain(&mut cell.bg) {
                    let nearest = known.entry(*color);
                    *color = *nearest
                        .or_insert_with_key(|&color| materials::nearest(&palette.colors, color));
                }
            }
            if bench.display.inverted
                && let Some(bg) = cell.bg
            {
                (cell.fg, cell.bg) = (bg, Some(cell.fg));
            }
        }
    }

    /// Draw the grid and what the tools mark on the terrain.
    fn shade(&self, shading: &Shading, cells: &mut [Cell], width: usize) {
        let camera = self.world.resource::<GameCamera>();
        let samples = self.world.resource::<SampleBuffer>();
        let terrain = &self.map.terrain;
        let height = cells.len() / width.max(1);
        for (i, cell) in cells.iter_mut().enumerate() {
            let [x, y] = [i % width, height - 1 - i / width].map(|v| 2 + 2 * v as u32);
            if let Some(place) = place(camera, samples, terrain, [x, y]) {
                cell.fg = shading.shade(&place, cell.fg);
                cell.bg = cell.bg.map(|bg| shading.shade(&place, bg));
            }
        }
    }
}

/// Swap what the renderer has with `stage`.
fn exchange(world: &mut World, stage: &mut Stage) {
    std::mem::swap(&mut *world.resource_mut(), &mut stage.terrain);
    std::mem::swap(&mut *world.resource_mut(), &mut stage.world);
}

/// The terrain that a cell shows, unless there is something else in it. `x` and `y` are its
/// first sample.
fn place(
    camera: &GameCamera,
    samples: &SampleBuffer,
    terrain: &RuntimeTerrain,
    [x, y]: [u32; 2],
) -> Option<Place> {
    let corners = [[0, 0], [1, 0], [0, 1], [1, 1]];
    let corners = corners.map(|[u, v]| *samples.sample_at(x + u, y + v));
    let is_terrain = |s: &Sample| s.height != Sample::CLEAR_HEIGHT && !s.is_mesh();
    if !corners.iter().all(is_terrain) {
        return None;
    }
    let heights = corners.map(|sample| f64::from(sample.height));
    let height = heights.iter().sum::<f64>() / 4.0;
    let rise = heights
        .iter()
        .fold(0.0, |rise: f64, h| rise.max((h - height).abs()));
    let m = &camera.inv_tm;
    let ground = |[x, y]: [f64; 2], z: f64| {
        [0, 1].map(|i| (m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i]) / HEIGHT_CELLS as f64)
    };
    let [x, y] = [x, y].map(f64::from);
    let at = ground([x + 1.0, y + 1.0], height);
    let [p, q, r, s] = [
        ([0.5, 0.5], 0),
        ([1.5, 0.5], 1),
        ([0.5, 1.5], 2),
        ([1.5, 1.5], 3),
    ]
    .map(|([u, v], corner)| ground([x + u, y + v], heights[corner]));
    // From sample to sample it is half a cell, twice.
    let right = [0, 1].map(|i| q[i] - p[i] + s[i] - r[i]);
    let up = [0, 1].map(|i| r[i] - p[i] + s[i] - q[i]);
    // Sprites are not marked in the samples, but they are above the ground.
    let ground = terrain.interpolate_height(at[0], at[1])? * f64::from(HEIGHT_SCALE);
    if height - ground > 4.0 * rise + 24.0 {
        return None;
    }
    Some(Place {
        at: [at[0], at[1], height],
        next: [right, up],
        rise: 2.0 * rise,
        elevated: corners.iter().any(|sample| sample.visual & ELEVATED != 0),
    })
}

/// Cells by rows from the top.
pub fn from_grid(grid: &AsciiCellGrid) -> Vec<Cell> {
    let rows = (0..grid.height).rev();
    let cells = rows.flat_map(|y| (0..grid.width).map(move |x| grid.cell_at(x, y)));
    let rgb = |[r, g, b, _]: [u8; 4]| [r, g, b];
    let cells = cells.map(|(glyph, fg, bg)| Cell {
        glyph: glyph.into(),
        fg: rgb(fg),
        bg: Some(rgb(bg)),
    });
    cells.collect()
}

/// The camera of the renderer for a view of the editor, which has no perspective and can look
/// from any height. `size` is in cells, `cell` in pixels.
fn camera(view: &View, size: [i32; 2], cell: [i32; 2]) -> GameCamera {
    let pixels = [0, 1].map(|i| (size[i] * cell[i]) as f32);
    let from: Matrix = view.matrix(pixels);
    let cells = HEIGHT_CELLS as f64;
    let mut tm = [0.0; 16];
    for (axis, count) in size.into_iter().enumerate() {
        // Two samples for a cell, after two at the border.
        let half = f64::from(count);
        tm[axis] = from[axis] * half / cells;
        tm[4 + axis] = from[4 + axis] * half / cells;
        tm[8 + axis] = from[8 + axis] * half;
        tm[12 + axis] = (from[12 + axis] + 1.0) * half + 2.0;
    }
    tm[10] = 1.0;
    tm[15] = 1.0;
    let (sin, cos) = f64::from(view.yaw).to_radians().sin_cos();
    let (tilt, flat) = f64::from(view.pitch).to_radians().sin_cos();
    let ahead = [
        -sin * flat / cells,
        cos * flat / cells,
        -tilt / f64::from(HEIGHT_SCALE),
    ];
    let mut camera = GameCamera {
        // There is no player whose shadow is to be drawn.
        pos: [0.0, 0.0, f32::MAX],
        yaw: view.yaw,
        perspective: false,
        mul: [tm[0], tm[1], tm[4], tm[5], 0.0, tm[9]],
        add: [tm[12], tm[13], 0.0],
        inv_tm: inverse(&tm).expect("a view can be inverted"),
        view_tm: tm,
        view_dir: ahead.map(|v| v as f32),
        ..default()
    };
    let [dw, dh] = size.map(|v| f64::from(2 * v + 4));
    camera.extract_frustum_planes(dw, dh);
    camera
}

fn runtime_terrain(patches: Vec<TerrainPatch>) -> RuntimeTerrain {
    RuntimeTerrain::build_from_parsed(&A3dTerrain::from_file(patches))
}

/// Change all patches and find out again how high they are.
fn update(node: &mut QuadNode, change: &mut impl FnMut(&mut RuntimePatch)) -> (u16, u16) {
    match node {
        QuadNode::Leaf(patch) => {
            change(patch);
            (patch.lo, patch.hi)
        }
        QuadNode::Interior { children, lo, hi } => {
            (*lo, *hi) = (u16::MAX, u16::MIN);
            for child in children.iter_mut().flatten() {
                let (child_lo, child_hi) = update(child, change);
                *lo = child_lo.min(*lo);
                *hi = child_hi.max(*hi);
            }
            (*lo, *hi)
        }
    }
}

fn read_sprite(library: &Library, name: &str) -> Option<SpriteAtlas> {
    let root = library.root()?;
    let file = format!("{}.xp", name.trim_end_matches(".xp"));
    let path: PathBuf = root.join("sprites").join(file);
    let mut sprite = parse_xp(&std::fs::read(&path).ok()?).ok()?;
    admit_sprite_glyphs(&mut sprite, &path, root.parent()?).ok()?;
    SpriteAtlas::from_xp(&sprite).ok()
}

/// The raw height that has to be in the middle of a picture to see all of a sprite.
fn middle_of(sprite: &SpriteAtlas) -> f32 {
    let [_, _, _, _, low, high] = sprite.bounds([0.0; 3]);
    ((low + high) * 0.5) as f32
}

/// The sheet that shows the player with a skin while it stands and walks.
pub fn skin_sheet(profile: u16) -> Option<String> {
    let mut appearance = Appearance::default();
    let skins = Skins::built_in();
    appearance.apply_profile(skins.profile(profile)?);
    Some(skins.look(&appearance, kind::IDLE_WALK)?.sheet.name())
}

/// Raw height of the slopes of the sample.
const SAMPLE_HEIGHT: f32 = 48.0;

/// Land in a material with slopes of all kinds, and its neighbors at the sides.
fn sample_terrain(material: u8) -> Vec<TerrainPatch> {
    const PATCHES: i32 = 5;
    let cells = HEIGHT_CELLS as i32;
    let end = PATCHES * cells;
    let height = |x: i32, y: i32| {
        let [x, y] = [x, y].map(|v| f64::from(v) / f64::from(end) * std::f64::consts::TAU);
        let hill = (x.sin() + 1.0) * (1.0 - y.cos());
        (hill * f64::from(SAMPLE_HEIGHT)) as u16
    };
    let places = (0..PATCHES).flat_map(|y| (0..PATCHES).map(move |x| (x, y)));
    let patches = places.map(|(x, y)| {
        let step = match x {
            0 => 1,
            _ if x == PATCHES - 1 => 2,
            _ => 0,
        };
        let raised = if x == PATCHES / 2 && y == 0 {
            ELEVATED
        } else {
            0
        };
        let visual = u16::from(material.saturating_add(step)) | raised;
        TerrainPatch {
            x: x - PATCHES / 2,
            y: y - PATCHES / 2,
            height: std::array::from_fn(|v| {
                std::array::from_fn(|u| height(x * cells + u as i32, y * cells + v as i32))
            }),
            visual: [[visual; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        }
    });
    patches.collect()
}
