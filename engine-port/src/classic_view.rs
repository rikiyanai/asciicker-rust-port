//! The pictures of a map with a free camera, for the map editor of Numabe. Port of
//! `web_classic_main.cpp`, without the game around it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::ecs::schedule::ExecutorKind;
use bevy::prelude::*;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::VISUAL_CELLS;
use crate::maps::MapChoice;
use crate::maps::load::{LoadError, LoadedMap, Progress, load_without_shadows, read_sprite};
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::WaterConfig;
use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::camera::GameCamera;
use crate::render::config::RenderConfig;
use crate::render::debug_cells::RenderDebugGrid;
use crate::render::effects::project_to_cell;
use crate::render::pipeline::{PipelineTiming, render_pipeline_system};
use crate::render::sample_buffer::{Sample, SampleBuffer};
use crate::render::shape_vector::{
    ShapeVectorAlphabetRegistry, ShapeVectorConfig, ShapeVectorFrameStats, ShapeVectorMode,
};
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::SpriteQueue;
use crate::render::types::AnsiCell;
use crate::session::map_markers;
use crate::terrain::RuntimeTerrain;
use crate::terrain::shadow::{ShadowPass, line_hit, patch_triangles};
use crate::ui::UiCells;
use crate::ui::data::{LocalVitals, MapMarkers};
use crate::ui::minimap::Minimap;
use crate::world::RuntimeWorld;
use crate::world::bsp::ray_intersects_bbox;
use crate::world::instance::{INST_VISIBLE, INST_VOLATILE, InstanceId, RuntimeInstance};

/// C++ knows no other level here.
pub const WATER: f32 = 55.0;
/// Raw height above every map.
const SKY: f64 = 70000.0;
/// How far a mesh may be from what is seen to be what is seen.
const PICK_TOLERANCE: f64 = 48.0;
const MAX_PREVIEWS: usize = 128;

pub struct ClassicView {
    world: World,
    schedule: Schedule,
    /// While shadows are missing.
    shadows: Option<ShadowPass>,
    /// What [`Self::show_meshes`] and [`Self::show_sprites`] have hidden.
    hidden: HashSet<InstanceId>,
    /// Sprites that are not on the map. The invisible ones can be replaced.
    previews: Vec<InstanceId>,
    preview_names: usize,
    loaded_at: Duration,
}

/// What is at a cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub pos: [f32; 3],
    pub mesh: Option<PickedMesh>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickedMesh {
    pub id: usize,
    pub name: String,
    pub mesh: String,
    pub hit: [f64; 3],
}

/// Raw heights at a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    pub terrain: Option<f64>,
    /// The highest surface, if that is a mesh.
    pub mesh: Option<f64>,
}

impl ClassicView {
    /// Load a map with the meshes in a folder. The shadows are for [`Self::bake_shadows`].
    /// `now` is the time since any moment, as everywhere here.
    pub fn load(map: &str, mesh_root: Option<PathBuf>, now: Duration) -> Result<Self, LoadError> {
        let choice = MapChoice {
            map: Some(map.to_string()),
            mesh_root,
            ..default()
        };
        let (loaded, shadows) = load_without_shadows(&choice, &Progress::default())?;
        let LoadedMap {
            terrain,
            world: instances,
            mut materials,
            meshes,
            sprites,
            map,
            ..
        } = loaded;
        // The C++ editor does not read the profiles of materials.
        materials
            .iter_mut()
            .for_each(|material| material.extended = None);
        let camera = GameCamera {
            pos: map.start.pos,
            yaw: map.start.yaw,
            ..default()
        };
        let mut registry = SpriteRegistry::default();
        registry.loaded.extend(sprites);

        let mut world = World::new();
        world.insert_resource(terrain);
        world.insert_resource(instances);
        world.insert_resource(RuntimeMaterials(materials));
        world.insert_resource(meshes);
        world.insert_resource(registry);
        world.insert_resource(camera);
        world.insert_resource(map_markers(&map));
        world.insert_resource(WaterConfig {
            water_z: WATER,
            ripple_time: 0.0,
        });
        world.insert_resource(ShapeVectorConfig {
            mode: ShapeVectorMode::OriginalOnly,
            ..default()
        });
        world.init_resource::<RenderConfig>();
        world.init_resource::<SampleBuffer>();
        world.init_resource::<AsciiCellGrid>();
        world.init_resource::<UiCells>();
        world.init_resource::<SpriteQueue>();
        world.init_resource::<PipelineTiming>();
        world.init_resource::<RenderDebugGrid>();
        world.init_resource::<ShapeVectorAlphabetRegistry>();
        world.init_resource::<ShapeVectorFrameStats>();
        let mut schedule = Schedule::default();
        schedule.set_executor_kind(ExecutorKind::SingleThreaded);
        schedule.add_systems(render_pipeline_system);
        Ok(Self {
            world,
            schedule,
            shadows: Some(shadows),
            hidden: HashSet::new(),
            previews: Vec::new(),
            preview_names: 0,
            loaded_at: now,
        })
    }

    /// Compute the shadows of this many patches more. Returns how many are left.
    pub fn bake_shadows(&mut self, patches: usize) -> usize {
        let Some(shadows) = &mut self.shadows else {
            return 0;
        };
        self.world
            .resource_scope(|world, mut terrain: Mut<RuntimeTerrain>| {
                let meshes = &world.resource::<MeshRegistry>().loaded;
                shadows.advance(&mut terrain, meshes, patches);
            });
        let pending = shadows.pending();
        if pending == 0 {
            self.shadows = None;
        }
        pending
    }

    pub fn camera(&self) -> &GameCamera {
        self.world.resource()
    }

    pub fn set_camera(&mut self, pos: [f32; 3], yaw: f32, zoom: f32, perspective: bool) {
        let mut camera = self.world.resource_mut::<GameCamera>();
        camera.pos = pos;
        camera.yaw = yaw;
        camera.zoom = if zoom > 0.0 { zoom } else { 1.0 };
        camera.perspective = perspective;
    }

    /// The cells of a picture, the lowest row first.
    pub fn render(
        &mut self,
        [width, height]: [u32; 2],
        minimap: bool,
        now: Duration,
    ) -> &[AnsiCell] {
        let world = &mut self.world;
        let grid = world.resource::<AsciiCellGrid>();
        if [grid.width, grid.height] != [width, height] {
            world.insert_resource(AsciiCellGrid::new(width, height));
        }
        let mut config = world.resource_mut::<RenderConfig>();
        [config.ascii_width, config.ascii_height] = [width, height];
        let size = [config.sample_width(), config.sample_height()].map(f64::from);
        let mut camera = world.resource_mut::<GameCamera>();
        camera.update(size[0], size[1]);
        camera.extract_frustum_planes(size[0], size[1]);
        let elapsed = now.saturating_sub(self.loaded_at);
        world.resource_mut::<WaterConfig>().ripple_time = elapsed.as_secs_f32();
        let mut time = Time::<()>::default();
        time.advance_to(now);
        world.insert_resource(time);
        self.schedule.run(world);
        if minimap {
            world.resource_scope(|world, mut cells: Mut<UiCells>| paint_minimap(world, &mut cells));
        }
        self.world.resource::<UiCells>().cells()
    }

    /// Show a sprite from a file at a place. Returns its number.
    pub fn add_preview(&mut self, file: &Path, pos: [f32; 3], yaw: f32) -> Result<usize, String> {
        let sprite = read_sprite(file).map_err(|error| error.to_string())?;
        let mut world = self.world.resource_mut::<RuntimeWorld>();
        let is_free = |id: &InstanceId| world.instances[id.0].flags() == 0;
        let number = self.previews.iter().position(is_free);
        let number = number.unwrap_or(self.previews.len());
        if number == MAX_PREVIEWS {
            return Err("there are too many sprites".into());
        }
        self.preview_names += 1;
        let sprite_name = format!("facade_preview_{}", self.preview_names);
        let instance = RuntimeInstance::Sprite {
            sprite_name: sprite_name.clone(),
            pos,
            yaw,
            anim: 0,
            frame: 0,
            reps: [0; 4],
            bbox: sprite.bounds(pos),
            flags: INST_VISIBLE | INST_VOLATILE,
        };
        if let Some(id) = self.previews.get(number) {
            world.instances[id.0] = instance;
        } else {
            let id = InstanceId(world.instances.len());
            world.instances.push(instance);
            world.flat_list.push(id);
            self.previews.push(id);
        }
        let mut sprites = self.world.resource_mut::<SpriteRegistry>();
        sprites.loaded.insert(sprite_name, sprite);
        Ok(number)
    }

    pub fn remove_preview(&mut self, number: usize) {
        let Some(id) = self.previews.get(number) else {
            return;
        };
        self.hidden.remove(id);
        let mut world = self.world.resource_mut::<RuntimeWorld>();
        if let RuntimeInstance::Sprite {
            sprite_name, flags, ..
        } = &mut world.instances[id.0]
        {
            *flags = 0;
            let name = std::mem::take(sprite_name);
            let mut sprites = self.world.resource_mut::<SpriteRegistry>();
            sprites.loaded.remove(&name);
        }
    }

    /// Show or hide the meshes with the name of an instance. Returns how many there are.
    pub fn show_meshes(&mut self, name: &str, visible: bool) -> usize {
        let is_named = |instance: &RuntimeInstance| matches!(instance, RuntimeInstance::Mesh { inst_name, .. } if inst_name == name);
        self.show(is_named, visible)[0]
    }

    /// Show or hide the instances of a sprite. Returns how many have changed.
    pub fn show_sprites(&mut self, name: &str, visible: bool) -> usize {
        let is_named = |instance: &RuntimeInstance| matches!(instance, RuntimeInstance::Sprite { sprite_name, .. } if sprite_name.trim_end_matches(".xp") == name.trim_end_matches(".xp"));
        self.show(is_named, visible)[1]
    }

    /// Returns how many match and how many of them have changed. Shows only what was hidden
    /// before, not what the map itself hides.
    fn show(&mut self, matches: impl Fn(&RuntimeInstance) -> bool, visible: bool) -> [usize; 2] {
        let mut world = self.world.resource_mut::<RuntimeWorld>();
        let [mut found, mut changed] = [0, 0];
        for (i, instance) in world.instances.iter_mut().enumerate() {
            if !matches(instance) {
                continue;
            }
            found += 1;
            let is_changed = match visible {
                true => self.hidden.remove(&InstanceId(i)),
                false => instance.is_visible() && self.hidden.insert(InstanceId(i)),
            };
            if is_changed {
                let (RuntimeInstance::Mesh { flags, .. } | RuntimeInstance::Sprite { flags, .. }) =
                    instance
                else {
                    continue;
                };
                *flags ^= INST_VISIBLE;
                changed += 1;
            }
        }
        [found, changed]
    }

    /// What the last picture shows at a cell; the lowest row is 0. `None` where there is nothing,
    /// for which C++ gives a place far below the map.
    pub fn pick(&self, cell: [i32; 2]) -> Option<Pick> {
        let samples = self.world.resource::<SampleBuffer>();
        let camera = self.camera();
        let height = samples.height_at_cell(cell)?;
        if height == Sample::CLEAR_HEIGHT {
            return None;
        }
        let pos = camera.unproject_seen(cell, height)?;
        Some(Pick {
            pos,
            mesh: self.mesh_at(cell, pos),
        })
    }

    /// The mesh to which the visible point belongs.
    fn mesh_at(&self, cell: [i32; 2], pos: [f32; 3]) -> Option<PickedMesh> {
        const DISTANCE: f64 = 4096.0;
        let camera = self.camera();
        let [low, high] = [0.0, 1e6].map(|height| camera.unproject_cell(cell, height));
        let (low, high) = (low?, high?);
        let along = [0, 1, 2].map(|i| high[i] as f64 - low[i] as f64);
        let length = along.iter().map(|v| v * v).sum::<f64>().sqrt();
        if length <= 1e-9 {
            return None;
        }
        // Away from the eye, which is above in one projection and behind in the other.
        let (sin, cos) = (camera.yaw as f64).to_radians().sin_cos();
        let is_backwards = match camera.perspective {
            true => along[0] * -sin + along[1] * cos < 0.0,
            false => along[2] > 0.0,
        };
        let length = if is_backwards { -length } else { length };
        let dir = along.map(|v| v / length);
        let pos = pos.map(f64::from);
        let origin = [0, 1, 2].map(|i| pos[i] - dir[i] * DISTANCE);
        let (id, distance) = self.hit_mesh(origin, dir)?;
        let hit = [0, 1, 2].map(|i| origin[i] + dir[i] * distance);
        if (distance - DISTANCE).abs() > PICK_TOLERANCE {
            return None;
        }
        let instances = &self.world.resource::<RuntimeWorld>().instances;
        let RuntimeInstance::Mesh {
            mesh_id, inst_name, ..
        } = &instances[id.0]
        else {
            return None;
        };
        Some(PickedMesh {
            id: id.0,
            name: inst_name.clone(),
            mesh: mesh_id.clone(),
            hit,
        })
    }

    /// The first visible mesh on a ray and its distance.
    fn hit_mesh(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<(InstanceId, f64)> {
        let meshes: &HashMap<String, AkmMesh> = &self.world.resource::<MeshRegistry>().loaded;
        let inverse = dir.map(|v| 1.0 / v);
        let mut nearest: Option<(InstanceId, f64)> = None;
        let instances = &self.world.resource::<RuntimeWorld>().instances;
        for (i, instance) in instances.iter().enumerate() {
            let RuntimeInstance::Mesh {
                mesh_id, tm, bbox, ..
            } = instance
            else {
                continue;
            };
            let limit = nearest.map_or(f64::INFINITY, |(_, distance)| distance);
            let is_missed = ray_intersects_bbox(bbox, origin, inverse, limit).is_none();
            if is_missed || !instance.is_visible() {
                continue;
            }
            let Some(mesh) = meshes.get(mesh_id) else {
                continue;
            };
            for face in &mesh.faces {
                let triangle = face.indices.map(|i| {
                    let v = &mesh.vertices[i as usize];
                    let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
                    [0, 1, 2].map(|i| tm[i] * x + tm[4 + i] * y + tm[8 + i] * z + tm[12 + i])
                });
                if let Some(distance) = first_hit(origin, dir, &triangle)
                    && nearest.is_none_or(|(_, nearest)| distance < nearest)
                {
                    nearest = Some((InstanceId(i), distance));
                }
            }
        }
        nearest
    }

    /// The highest surfaces at a position.
    pub fn ground(&self, [x, y]: [f32; 2]) -> Ground {
        let origin = [x as f64, y as f64, SKY];
        let down = [0.0, 0.0, -1.0];
        let patch = [x, y].map(|v| (v / VISUAL_CELLS as f32).floor() as i32);
        let terrain = self.world.resource::<RuntimeTerrain>();
        let terrain = terrain.get_patch_at(patch[0], patch[1]).and_then(|patch| {
            let hits = patch_triangles(patch).filter_map(|t| first_hit(origin, down, &t));
            hits.min_by(f64::total_cmp).map(|distance| SKY - distance)
        });
        let mesh = self
            .hit_mesh(origin, down)
            .map(|(_, distance)| SKY - distance);
        Ground {
            terrain,
            mesh: mesh.filter(|&mesh| mesh > terrain.unwrap_or(-1.0)),
        }
    }

    /// Cell of a position in the last picture and its depth. `None` behind the camera.
    pub fn project(&self, pos: [f32; 3]) -> Option<[i32; 3]> {
        project_to_cell(self.camera(), pos)
    }
}

/// How far ahead the ray meets the triangle.
fn first_hit(origin: [f64; 3], dir: [f64; 3], triangle: &[[f64; 3]; 3]) -> Option<f64> {
    line_hit(origin, dir, triangle).filter(|&distance| distance >= 0.0)
}

/// The camera stands for the player.
fn paint_minimap(world: &World, cells: &mut UiCells) {
    let camera = world.resource::<GameCamera>();
    let local = LocalVitals {
        pos: camera.pos,
        dir: camera.yaw,
        yaw: camera.yaw,
        ..default()
    };
    Minimap {
        local: &local,
        planet: None,
        zoom: camera.zoom,
        actors: &[],
        markers: &world.resource::<MapMarkers>().0,
        water: world.resource::<WaterConfig>().water_z,
        terrain: world.resource(),
        materials: &world.resource::<RuntimeMaterials>().0,
        world: world.resource(),
        meshes: &world.resource::<MeshRegistry>().loaded,
    }
    .paint(cells);
}
