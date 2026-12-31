//! The renderer: draws the world into the cells of the output grid each frame.
//!
//! [`scene_pass`] draws terrain, meshes, shadow and reflections into the sample buffer,
//! [`cell_pass`] turns the samples into cells, and the sprites follow from far to near.
//! `PipelineTiming` tells how long each part took.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::platform::time::Instant;
use bevy::prelude::*;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::WaterConfig;
use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::camera::GameCamera;
use crate::render::config::RenderConfig;
use crate::render::debug_cells::RenderDebugGrid;
use crate::render::effects::{self, Effects};
use crate::render::extended_cells::ExtendedCells;
use crate::render::figure::ProjectedFigure;
use crate::render::glide::{self, Glide, Layer, Layers};
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sample_buffer::SampleBuffer;
use crate::render::shape_vector::{
    LightnessTable, ShapeVectorAlphabetRegistry, ShapeVectorAnalyzer, ShapeVectorConfig,
    ShapeVectorFrameStats, ShapeVectorMatcher, ShapeVectorMode,
};
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{
    Canvas, ProjectedSprite, SpriteQueue, SpriteRenderEntry, animate,
};
use crate::render::types::AnsiCell;
use crate::render::water::Ripples;
use crate::render::waterfalls::Waterfalls;
use crate::render::{cell_pass, scene_pass, spherical};
use crate::terrain::RuntimeTerrain;
use crate::ui::UiCells;
use crate::world::RuntimeWorld;
use crate::world::instance::{Bbox, RuntimeInstance};

// ---------------------------------------------------------------------------
// PipelineTiming Resource
// ---------------------------------------------------------------------------

/// How long the parts of the last frame took, in microseconds.
///
/// Several parts are drawn together, band by band on all threads. They count by their share of
/// that time, so the parts add up to the total.
#[derive(Resource, Default, Debug, Clone)]
#[cfg_attr(
    feature = "inspector",
    derive(bevy_inspector_egui::prelude::InspectorOptions, Reflect)
)]
pub struct PipelineTiming {
    /// Finding what is visible and projecting it to the screen.
    pub project_us: u64,
    /// Clearing the sample buffer.
    pub clear_us: u64,
    /// Terrain.
    pub terrain_us: u64,
    /// Meshes.
    pub world_us: u64,
    /// Shadow of the player.
    pub shadow_us: u64,
    /// The mirrored world in the water, or the water of a sphere.
    pub reflection_us: u64,
    /// Samples to palette cells.
    pub resolve_us: u64,
    /// Ripples of the water.
    pub ripple_us: u64,
    /// Finding the glyphs that look like the samples.
    pub matching_us: u64,
    /// Final glyphs and colors, written to the grid.
    pub output_us: u64,
    /// Sprites, effects and health bars.
    pub sprite_us: u64,
    /// Total frame duration in microseconds.
    pub total_us: u64,
}

// ---------------------------------------------------------------------------
// Pipeline helpers
// ---------------------------------------------------------------------------

/// Ensure the SampleBuffer matches the current RenderConfig dimensions.
///
/// If dimensions mismatch (e.g. window resize), reallocate the buffer.
/// SampleBuffer.width stores SAMPLE width (2*ascii_w+4), NOT ascii width.
fn ensure_buffer_size(buf: &mut SampleBuffer, config: &RenderConfig) {
    let expected_sample_w = 2 * config.ascii_width + 4;
    let expected_sample_h = 2 * config.ascii_height + 4;
    if buf.width != expected_sample_w || buf.height != expected_sample_h {
        *buf = SampleBuffer::new(config.ascii_width, config.ascii_height);
    }
}

/// Project a world-space position to screen-space ASCII cell coordinates.
///
/// Returns `Some((screen_x, screen_y))` if the position is in front of the camera,
/// or `None` if behind.
pub fn project_world_to_screen(pos: &[f32; 3], camera: &GameCamera) -> Option<(i32, i32)> {
    let hc = crate::asset_loader::constants::HEIGHT_CELLS as f64;
    let [x, y, z] = pos.map(f64::from);
    let [sx, sy] = camera.project_point([x * hc, y * hc, z])?;

    // Convert from sample-space to ASCII cell coordinates
    let ascii_x = ((sx - 2.0) / 2.0) as i32;
    let ascii_y = ((sy - 2.0) / 2.0) as i32;

    Some((ascii_x, ascii_y))
}

// ---------------------------------------------------------------------------
// Camera terrain initialization
// ---------------------------------------------------------------------------

/// One-shot system: after terrain first loads, set camera z to terrain surface height.
///
/// Without this, the camera starts at z=0 while terrain may be at elevation 40960,
/// causing all terrain to project off-screen. This mimics the C++ behavior where the
/// player spawns ON the terrain surface.
pub fn camera_terrain_init_system(
    mut camera: ResMut<GameCamera>,
    terrain: Res<RuntimeTerrain>,
    config: Res<RenderConfig>,
    mut initialized: Local<bool>,
) {
    if *initialized || terrain.root.is_none() {
        return;
    }
    *initialized = true;

    // Find the patch at camera's (x,y) or nearest patch (patches are VISUAL_CELLS wide)
    let cells = crate::asset_loader::constants::VISUAL_CELLS as f32;
    let cam_x = (camera.pos[0] / cells).floor() as i32;
    let cam_y = (camera.pos[1] / cells).floor() as i32;

    let height = if let Some(patch) = terrain.get_patch_at(cam_x, cam_y) {
        // Use center height vertex of the patch
        patch.height[2][2]
    } else {
        // Find nearest patch
        let mut best_height = 0u16;
        let mut best_dist = f64::MAX;
        terrain.for_each_patch(|patch| {
            let dx = ((patch.x as f32 + 0.5) * cells - camera.pos[0]) as f64;
            let dy = ((patch.y as f32 + 0.5) * cells - camera.pos[1]) as f64;
            let d = dx * dx + dy * dy;
            if d < best_dist {
                best_dist = d;
                best_height = patch.height[2][2];
            }
        });
        best_height
    };

    camera.pos[2] = height as f32;
    info!(
        "Camera z initialized to terrain height: {} (raw u16) at pos=[{}, {}, {}]",
        height, camera.pos[0], camera.pos[1], camera.pos[2]
    );

    // Recompute view matrix with corrected z position
    let dw = config.sample_width() as f64;
    let dh = config.sample_height() as f64;
    camera.update(dw, dh);
    camera.extract_frustum_planes(dw, dh);
}

// ---------------------------------------------------------------------------
// Pipeline system
// ---------------------------------------------------------------------------

/// Draw the frame. Runs in PostUpdate, after the sprites of the characters were pushed.
#[allow(clippy::too_many_arguments)]
pub fn render_pipeline_system(
    terrain: Res<RuntimeTerrain>,
    world_data: Res<RuntimeWorld>,
    camera: Res<GameCamera>,
    materials: Option<Res<RuntimeMaterials>>,
    mesh_registry: Res<MeshRegistry>,
    mut config: ResMut<RenderConfig>,
    mut sample_buffer: ResMut<SampleBuffer>,
    output: OutputParams,
    mut sprites: SpriteParams,
    mut timing: ResMut<PipelineTiming>,
    water_config: Res<WaterConfig>,
    shape_vector_config: Res<ShapeVectorConfig>,
    shape_vector_alphabets: Res<ShapeVectorAlphabetRegistry>,
    shape_vec_matcher: Option<ResMut<ShapeVectorMatcher>>,
    mut shape_vector_stats: ResMut<ShapeVectorFrameStats>,
    (debug_grid, extended_cells, mut memory): (
        Option<ResMut<RenderDebugGrid>>,
        Option<ResMut<ExtendedCells>>,
        Local<FrameMemory>,
    ),
) {
    let frame_start = Instant::now();
    let memory = &mut *memory;
    let mut debug_grid = debug_grid;
    let us = |time: Duration| time.as_micros() as u64;
    let OutputParams {
        grid: mut cell_grid,
        ui,
        layers,
    } = output;

    // STEP 1: Sync RenderConfig with AsciiCellGrid on window resize.
    // handle_window_resize (output/mod.rs) updates AsciiCellGrid but not RenderConfig.
    if config.ascii_width != cell_grid.width || config.ascii_height != cell_grid.height {
        config.ascii_width = cell_grid.width;
        config.ascii_height = cell_grid.height;
    }

    // STEP 2: Buffer resize (exclusive &mut SampleBuffer borrow).
    ensure_buffer_size(&mut sample_buffer, &config);

    // One-time diagnostic: log camera, terrain, and material info
    {
        static DIAG_LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if terrain.root.is_some() && !DIAG_LOGGED.load(std::sync::atomic::Ordering::Relaxed) {
            DIAG_LOGGED.store(true, std::sync::atomic::Ordering::Relaxed);
            info!(
                "Pipeline: camera pos={:?} yaw={} | terrain patches={} | grid={}x{} sample={}x{}",
                camera.pos,
                camera.yaw,
                terrain.patch_count,
                cell_grid.width,
                cell_grid.height,
                sample_buffer.width,
                sample_buffer.height,
            );
            // Material and height distribution across all patches
            let mut height_min = u16::MAX;
            let mut height_max = 0u16;
            let mut visual_zero = 0u64;
            let mut visual_nonzero = 0u64;
            let mut unique_vis = std::collections::HashSet::new();
            terrain.for_each_patch(|patch| {
                for row in &patch.height {
                    for &h in row {
                        if h < height_min {
                            height_min = h;
                        }
                        if h > height_max {
                            height_max = h;
                        }
                    }
                }
                for row in &patch.visual {
                    for &v in row {
                        if v == 0 {
                            visual_zero += 1;
                        } else {
                            visual_nonzero += 1;
                        }
                        unique_vis.insert(v);
                    }
                }
            });
            info!(
                "Terrain: heights [{},{}] | visual: {} zero, {} nonzero, {} unique indices",
                height_min,
                height_max,
                visual_zero,
                visual_nonzero,
                unique_vis.len()
            );
            // Log first few non-zero material colors
            if let Some(mats) = materials.as_ref() {
                let mut shown = 0;
                for idx in unique_vis.iter().take(8) {
                    if (*idx as usize) < mats.0.len() {
                        let mc = &mats.0[*idx as usize].shade[0][8]; // elevation 0, mid diffuse
                        info!(
                            "Material[{}]: fg={:?} gl={} bg={:?}",
                            idx, mc.fg, mc.gl, mc.bg
                        );
                        shown += 1;
                    }
                }
                if shown == 0 {
                    info!("No material samples to show");
                }
            }
        }
    }

    // Every stage below works with the water level that is actually drawn.
    // On a sphere the heights in the samples have another meaning, there is no reflection and
    // the water does not move.
    let water_surface = camera.water_surface(water_config.water_z);
    let sphere_view = camera.sphere_view.as_ref();
    let water_level = sphere_view.map_or(water_surface, |_| f32::NEG_INFINITY);

    let placed = sprites.placed_meshes(&mesh_registry);

    // What a window moves by less than a cell.
    let mut layers = layers.filter(|layers| layers.is_on);
    if let Some(layers) = &mut layers {
        layers.begin(cell_grid.cells_count());
    }
    let size = [sample_buffer.width, sample_buffer.height].map(f64::from);
    let glide = layers.as_ref().and_then(|_| Glide::new(&camera, size));
    let ground = glide.as_ref().map_or(&*camera, |glide| &glide.ground);

    // STEP 3: The world, as samples.
    let scene = scene_pass::Scene {
        camera: ground,
        shadow: glide.as_ref().map_or(&*camera, |glide| &glide.shadow),
        terrain: &terrain,
        world: &world_data,
        mesh_registry: &mesh_registry,
        placed: &placed,
        materials: materials.as_ref().map(|materials| &materials.0[..]),
        water: water_surface,
    };
    let drawn = match sphere_view {
        Some(view) => spherical::draw(view, &scene, &mut sample_buffer, &mut memory.sphere),
        None => scene_pass::draw(&scene, &mut sample_buffer, &mut memory.scene),
    };
    timing.project_us = us(drawn.project);
    timing.clear_us = us(drawn.clear);
    timing.terrain_us = us(drawn.terrain);
    timing.world_us = us(drawn.meshes);
    timing.shadow_us = us(drawn.shadow);
    timing.reflection_us = us(drawn.reflection);

    // F242 diagnostic: log water state for first frame
    {
        static WATER_DIAG: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if terrain.root.is_some() && !WATER_DIAG.load(std::sync::atomic::Ordering::Relaxed) {
            WATER_DIAG.store(true, std::sync::atomic::Ordering::Relaxed);
            let underwater = sample_buffer
                .samples
                .iter()
                .filter(|s| {
                    s.height > crate::render::sample_buffer::Sample::CLEAR_HEIGHT
                        && s.height < water_level
                })
                .count();
            let reflected = sample_buffer
                .samples
                .iter()
                .filter(|s| {
                    s.spare & crate::render::sample_buffer::spare_bits::PARITY_MASK
                        == crate::render::sample_buffer::spare_bits::REFLECTION
                })
                .count();
            info!(
                "F242 water: water_z={} camera_z={} underwater_samples={} reflected_samples={} reflection_us={}",
                water_level, camera.pos[2], underwater, reflected, timing.reflection_us,
            );
        }
    }

    // STEP 4: The samples, as cells.
    if let Some(mats) = materials.as_ref() {
        let size = (config.ascii_width * config.ascii_height) as usize;
        memory.cells.resize(size, AnsiCell::default());
        if let Some(debug_grid) = &mut debug_grid {
            debug_grid.ensure_size(config.ascii_width, config.ascii_height);
        }

        let config = &*shape_vector_config;
        let matcher = shape_vec_matcher.filter(|_| config.mode != ShapeVectorMode::OriginalOnly);
        let matcher = matcher.map(|mut matcher| {
            if matcher.active_alphabet() != config.alphabet {
                let alphabet = shape_vector_alphabets.get(config.alphabet);
                matcher.rebuild_from_alphabet(config.alphabet, alphabet);
            }
            matcher.into_inner()
        });
        if matcher.is_some() && (memory.lightness.is_empty() || mats.is_changed()) {
            memory.lightness = LightnessTable::new(&mats.0);
        }
        let has_water = water_level > f32::NEG_INFINITY;
        let pass = cell_pass::CellPass {
            samples: &sample_buffer,
            materials: &mats.0,
            water: water_level,
            is_sphere: sphere_view.is_some(),
            ripples: has_water.then(|| Ripples::new(ground, water_level, water_config.ripple_time)),
            config,
            analyzer: matcher.map(|matcher| {
                let alphabet = shape_vector_alphabets.get(config.alphabet);
                ShapeVectorAnalyzer::new(&sample_buffer, alphabet, config, matcher, water_level)
            }),
            lightness: &memory.lightness,
        };
        let drawn = cell_pass::draw(
            &pass,
            &mut memory.cells,
            &mut cell_grid,
            debug_grid.as_deref_mut(),
            &mut memory.bands,
        );
        *shape_vector_stats = drawn.0;
        timing.resolve_us = us(drawn.1.resolve);
        timing.ripple_us = us(drawn.1.ripple);
        timing.matching_us = us(drawn.1.matching);
        timing.output_us = us(drawn.1.output);
        if let Some(mut extended_cells) = extended_cells {
            extended_cells.collect(&sample_buffer, &mats.0, &cell_grid);
        }
    }

    // Diagnostic: log resolve stats for first 3 frames
    {
        static RESOLVE_FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let frame = RESOLVE_FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if materials.is_some() && frame < 3 {
            let non_clear = sample_buffer
                .samples
                .iter()
                .filter(|s| s.height != crate::render::sample_buffer::Sample::CLEAR_HEIGHT)
                .count();
            let mesh_samples = sample_buffer
                .samples
                .iter()
                .filter(|s| {
                    s.height != crate::render::sample_buffer::Sample::CLEAR_HEIGHT
                        && s.spare & crate::render::sample_buffer::spare_bits::MESH_FLAG != 0
                })
                .count();
            let non_space = cell_grid
                .char_indices
                .iter()
                .filter(|&&c| c != 0 && c != 32)
                .count();
            info!(
                "Resolve[frame {}]: {}/{} samples filled ({} mesh), {}/{} glyphs visible, {} meshes loaded | sv ov={} fb={} thr={} clr={} uw={} blank={} colored_blank={} avg_d={:.4} rej_d={:.4}",
                frame,
                non_clear,
                sample_buffer.samples.len(),
                mesh_samples,
                non_space,
                cell_grid.char_indices.len(),
                mesh_registry.loaded.len(),
                shape_vector_stats.selector_override_cells,
                shape_vector_stats.resolve_fallback_cells,
                shape_vector_stats.threshold_skip_cells,
                shape_vector_stats.clear_skip_cells,
                shape_vector_stats.underwater_skip_cells,
                shape_vector_stats.final_space_cells,
                shape_vector_stats.colored_space_cells,
                shape_vector_stats.avg_matched_distance(),
                shape_vector_stats.avg_threshold_distance(),
            );
        }
    }

    // STEP 5: Sprites, from far to near.
    let t6 = Instant::now();
    let mut entries: Vec<_> = sprites.queue.drain().collect();
    if materials.is_some() {
        let time_us = sprites
            .time
            .as_ref()
            .map_or(0, |time| time.elapsed().as_micros() as u64);
        let first_world_sprite = entries.len();
        let bounds = queue_world_sprites(&world_data, time_us, &sprites.registry, &mut entries);
        let has_water = water_level > f32::NEG_INFINITY;
        let mirrored = has_water.then(|| ground.reflected(water_level));
        let passes = [
            Some((ground, None)),
            mirrored.as_ref().map(|mirror| (mirror, Some(water_level))),
        ];
        let size = [config.ascii_width, config.ascii_height].map(|cells| cells as i32);
        let mut visible = Vec::new();
        for (pass, &(camera, mirror)) in passes.iter().flatten().enumerate() {
            let planes = camera.planes_above_water(water_level);
            for (i, entry) in entries.iter().enumerate() {
                let is_culled = i >= first_world_sprite
                    && !RuntimeWorld::bbox_inside_frustum(bounds[i - first_world_sprite], &planes);
                if is_culled {
                    continue;
                }
                // Who moves is drawn on cells of its own.
                let locked = glide.as_ref().filter(|_| entry.is_character);
                let locked = match locked {
                    Some(glide) => {
                        let exact = &glide.exact;
                        let mirror = (pass > 0).then(|| exact.reflected(water_level));
                        let anchor = render_space(entry.pos);
                        match glide::locked(mirror.as_ref().unwrap_or(exact), anchor) {
                            Some(locked) => Some(locked),
                            None => continue,
                        }
                    }
                    None => None,
                };
                let camera = locked.as_ref().map_or(camera, |(camera, _)| camera);
                let atlas = sprites.registry.loaded.get(&entry.sprite_name);
                let sprite =
                    atlas.and_then(|atlas| ProjectedSprite::new(entry, atlas, camera, mirror));
                let creature = entry.creature.as_ref();
                let creature =
                    creature.and_then(|pose| ProjectedFigure::new(pose, camera, size, mirror));
                let moved = locked.map(|(_, moved)| moved);
                if let Some(mut body) = Visible::new(creature, sprite, moved) {
                    body.local = entry.local_body && mirror.is_none();
                    body.npc = entry.npc && mirror.is_none();
                    visible.push(body);
                }
            }
        }
        // Of two at the same distance, such as a sprite and its reflection, the one found first is
        // drawn first. C++ leaves that to `render_order_bias`, which it never sets.
        visible.sort_by(|a, b| b.dist.total_cmp(&a.dist));
        // The ground with everything that stands on it is a picture of its own. What it hides of
        // the others is known by the heights of the samples.
        visible.sort_by_key(|sprite| sprite.moved.is_some());
        let standing = visible.partition_point(|sprite| sprite.moved.is_none());

        let raptures = sprites.effects.as_ref().map_or(&[][..], |e| &e.raptures);
        let bolts = sprites.effects.as_ref().map_or(&[][..], |e| &e.bolts);
        let mut canvas = Canvas {
            cells: &mut memory.cells,
            width: config.ascii_width as usize,
            samples: &mut sample_buffer,
            drawn: Vec::new(),
        };
        if let Some(waterfalls) = &sprites.waterfalls {
            waterfalls.paint(&mut canvas, ground, water_level, water_config.ripple_time);
        }
        for bolt in bolts {
            effects::draw_bolt(&mut canvas, ground, bolt);
        }
        let before_sprites = (!raptures.is_empty()).then(|| canvas.cells.to_vec());
        blit_group(
            &mut visible[..standing],
            &mut canvas,
            water_level,
            |_, _, _| {},
        );
        let mut drawn = Vec::new();
        if let (Some(layers), Some(glide)) = (&mut layers, &glide) {
            layers.shift = Some(glide.shift);
            drawn = std::mem::take(&mut canvas.drawn);
            for &i in &drawn {
                write_cell(&mut cell_grid, i, canvas.cells[i]);
            }
            match &mut layers.ground {
                Some(ground) => ground.clone_from(&cell_grid),
                ground => *ground = Some(cell_grid.clone()),
            }
        }
        let mut mark = |canvas: &Canvas, from: usize, moved: Option<[f32; 2]>| {
            if let (Some(layers), Some(moved)) = (&mut layers, moved) {
                for &i in &canvas.drawn[from..] {
                    layers.cells[i] = Layer::Moving(moved);
                }
            }
        };
        blit_group(
            &mut visible[standing..],
            &mut canvas,
            water_level,
            &mut mark,
        );
        let from = canvas.drawn.len();
        if let Some(before_sprites) = before_sprites {
            for rapture in raptures {
                effects::draw_beam(&mut canvas, ground, rapture, &before_sprites);
            }
        }
        if let Some(saucer) = sprites.registry.loaded.get(effects::SAUCER) {
            for rapture in raptures {
                effects::draw_saucer(&mut canvas, ground, rapture, saucer, water_level);
            }
        }
        mark(&canvas, from, glide.as_ref().map(|glide| glide.shift.cells));
        for sprite in &visible {
            if let Some(projected) = &sprite.sprite {
                let from = canvas.drawn.len();
                let focus = ground.view_ofs.map(|v| (v as i32 - 1) >> 1);
                if !sprite.local && effects::bar_covers_focus(projected.cell, focus) {
                    continue;
                }
                effects::draw_health_bar(&mut canvas, projected);
                mark(&canvas, from, sprite.moved);
            }
        }
        drawn.append(&mut canvas.drawn);
        for i in drawn {
            let cell = memory.cells[i];
            write_cell(&mut cell_grid, i, cell);
            if let Some(debug_grid) = &mut debug_grid {
                debug_grid.cells[i].final_glyph = cell.gl as u16;
            }
        }
        if let Some(mut ui) = ui {
            ui.load_world(config.ascii_width, &mut memory.cells);
        }
    }
    timing.sprite_us = us(t6.elapsed());
    timing.total_us = us(frame_start.elapsed());
}

fn write_cell(grid: &mut AsciiCellGrid, i: usize, cell: AnsiCell) {
    let rgba = |color: u8| {
        let [r, g, b] = XTERM_256_PALETTE[color as usize];
        [r, g, b, 255]
    };
    grid.char_indices[i] = cell.gl as u16;
    grid.fg_colors[i] = rgba(cell.fg);
    grid.bg_colors[i] = rgba(cell.bk);
}

fn render_space([x, y, z]: [f32; 3]) -> [f64; 3] {
    let cells = crate::asset_loader::constants::HEIGHT_CELLS as f32;
    [x * cells, y * cells, z].map(f64::from)
}

/// Memory that the next frame uses again.
#[derive(Default)]
pub struct FrameMemory {
    scene: scene_pass::SceneMemory,
    sphere: spherical::SphereMemory,
    cells: Vec<AnsiCell>,
    bands: Vec<cell_pass::BandMemory>,
    /// Of the materials.
    lightness: LightnessTable,
}

/// Where the picture goes.
#[derive(SystemParam)]
pub struct OutputParams<'w> {
    grid: ResMut<'w, AsciiCellGrid>,
    /// The same picture as palette cells, for the interface to draw on.
    ui: Option<ResMut<'w, UiCells>>,
    /// Which cells of it move.
    layers: Option<ResMut<'w, Layers>>,
}

/// The sprites to draw and the data they need.
#[derive(SystemParam)]
pub struct SpriteParams<'w> {
    waterfalls: Option<Res<'w, Waterfalls>>,
    queue: ResMut<'w, SpriteQueue>,
    registry: Res<'w, SpriteRegistry>,
    time: Option<Res<'w, Time>>,
    effects: Option<Res<'w, Effects>>,
    placed: Option<Res<'w, PlacedMeshes>>,
}

impl SpriteParams<'_> {
    fn placed_meshes<'a>(
        &'a self,
        registry: &'a MeshRegistry,
    ) -> Vec<(&'a AkmMesh, &'a [f64; 16])> {
        let placed = self.placed.iter().flat_map(|placed| &placed.0);
        placed
            .filter_map(|(name, tm)| Some((registry.loaded.get(name)?, tm)))
            .collect()
    }
}

/// Meshes that do not belong to the map: name in the `MeshRegistry` and transform. Heights are
/// raw.
#[derive(Resource, Default)]
pub struct PlacedMeshes(pub Vec<(String, [f64; 16])>);

/// Append the visible sprites of the world to `entries` and return their bounds.
fn queue_world_sprites<'a>(
    world: &'a RuntimeWorld,
    time_us: u64,
    registry: &SpriteRegistry,
    entries: &mut Vec<SpriteRenderEntry>,
) -> Vec<&'a Bbox> {
    let mut bounds = Vec::new();
    for instance in &world.instances {
        let RuntimeInstance::Sprite {
            sprite_name,
            pos,
            yaw,
            anim,
            frame,
            reps,
            bbox,
            ..
        } = instance
        else {
            continue;
        };
        if !instance.is_visible() {
            continue;
        }
        let Some(atlas) = registry.loaded.get(sprite_name) else {
            continue;
        };
        let anim = atlas.anim_or_first(*anim);
        entries.push(SpriteRenderEntry {
            sprite_name: sprite_name.clone(),
            pos: *pos,
            yaw: *yaw,
            anim,
            frame: animate(atlas.anims[anim], *frame, *reps, time_us),
            ..default()
        });
        bounds.push(bbox);
    }
    bounds
}

/// What is drawn for a [`SpriteRenderEntry`], or its reflection.
struct Visible<'a> {
    local: bool,
    npc: bool,
    creature: Option<ProjectedFigure<'a>>,
    /// Sits on the creature, if there is one.
    sprite: Option<ProjectedSprite<'a>>,
    dist: f32,
    /// By how many cells the output has to move its picture, if that is another way than the
    /// ground.
    moved: Option<[f32; 2]>,
}

// Reserve only cells the ordinary depth-tested local blit actually wrote.
// A crossing NPC must not replace those cells or their sub-cell movement.
fn blit_group(
    group: &mut [Visible<'_>],
    canvas: &mut Canvas,
    water: f32,
    mut mark: impl FnMut(&Canvas, usize, Option<[f32; 2]>),
) {
    if let Some(player) = group.iter().find(|v| v.local) {
        if let Some(origin) = player.sprite.as_ref().map(|s| s.cell) {
            // Match CP437's close-actor pass. Distant NPCs keep their
            // depth order relative to items, reflections and scenery.
            for v in group.iter_mut().filter(|v| v.npc) {
                if let Some(s) = &v.sprite {
                    v.npc = s.health.is_some_and(|[_, max]| max > 0)
                        && s.cell[0].abs_diff(origin[0]) <= 12
                        && s.cell[1].abs_diff(origin[1]) <= 14;
                }
            }
        }
        // Resolve foreground props first so an obscured actor is shaded even
        // when the canopy sprite was nearer in the original distance order.
        group.sort_by_key(|v| {
            if v.npc {
                2
            } else if v.local {
                1
            } else {
                0
            }
        });
    }
    let mut ink: Vec<(usize, AnsiCell)> = Vec::new();
    for sprite in group {
        let from = canvas.drawn.len();
        sprite.blit(canvas, water);
        if sprite.local {
            ink.extend(canvas.drawn[from..].iter().map(|&i| (i, canvas.cells[i])));
            ink.sort_unstable_by_key(|&(i, _)| i);
        } else if sprite.npc && !ink.is_empty() {
            let mut end = from;
            for j in from..canvas.drawn.len() {
                let i = canvas.drawn[j];
                if let Ok(k) = ink.binary_search_by_key(&i, |&(at, _)| at) {
                    canvas.cells[i] = ink[k].1;
                } else {
                    canvas.drawn[end] = i;
                    end += 1;
                }
            }
            canvas.drawn.truncate(end);
        }
        mark(canvas, from, sprite.moved);
    }
}

impl<'a> Visible<'a> {
    fn new(
        creature: Option<ProjectedFigure<'a>>,
        sprite: Option<ProjectedSprite<'a>>,
        moved: Option<[f32; 2]>,
    ) -> Option<Self> {
        let own = creature.as_ref().map(|creature| creature.dist);
        let dist = own.or(sprite.as_ref().map(|sprite| sprite.dist))?;
        Some(Self {
            local: false,
            npc: false,
            creature,
            sprite,
            dist,
            moved,
        })
    }

    fn blit(&self, canvas: &mut Canvas, water: f32) {
        let creature = self.creature.as_ref();
        let covered = creature.map_or(Vec::new(), |creature| creature.blit(canvas, water));
        let Some(sprite) = &self.sprite else {
            return;
        };
        // The world may hide the rider, but not the own animal.
        let samples = |canvas: &Canvas, i: usize| canvas.samples.samples[i].height;
        let heights: Vec<f32> = covered.iter().map(|&(i, _)| samples(canvas, i)).collect();
        for &(i, before) in &covered {
            canvas.samples.samples[i].height = before;
        }
        sprite.blit(canvas, water);
        for (&(i, _), height) in covered.iter().zip(heights) {
            let sample = &mut canvas.samples.samples[i];
            sample.height = sample.height.max(height);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::mesh_shader::render_meshes;

    #[test]
    fn test_ensure_buffer_size_resizes() {
        // Config says 10x10, buffer is wrong size
        let config = RenderConfig {
            ascii_width: 10,
            ascii_height: 10,
        };
        let mut buf = SampleBuffer::new(5, 5); // wrong size: 14x14

        ensure_buffer_size(&mut buf, &config);

        assert_eq!(buf.width, 2 * 10 + 4);
        assert_eq!(buf.height, 2 * 10 + 4);
    }

    #[test]
    fn test_ensure_buffer_size_noop() {
        let config = RenderConfig {
            ascii_width: 10,
            ascii_height: 10,
        };
        let buf_before = SampleBuffer::new(10, 10);
        let expected_w = buf_before.width;
        let expected_h = buf_before.height;
        let expected_len = buf_before.samples.len();

        let mut buf = SampleBuffer::new(10, 10);
        ensure_buffer_size(&mut buf, &config);

        assert_eq!(buf.width, expected_w);
        assert_eq!(buf.height, expected_h);
        assert_eq!(buf.samples.len(), expected_len);
    }

    #[test]
    fn test_project_world_to_screen() {
        use crate::render::camera::GameCamera;

        let mut camera = GameCamera {
            pos: [10.0, 10.0, 0.0],
            yaw: 0.0,
            zoom: 1.0,
            perspective: true,
            ..GameCamera::default()
        };
        camera.update(484.0, 274.0);
        camera.extract_frustum_planes(484.0, 274.0);

        // Camera origin should project near screen center
        let result = project_world_to_screen(&[10.0, 10.0, 0.0], &camera);
        assert!(result.is_some(), "Camera origin should project to screen");

        let (sx, sy) = result.unwrap();
        // Should be near the center (240/2=120, 135/2=67 approximately)
        assert!(sx > 50 && sx < 200, "Screen X {sx} should be near center");
        assert!(sy > 20 && sy < 120, "Screen Y {sy} should be near center");
    }

    #[test]
    fn test_pipeline_timing_default() {
        let timing = PipelineTiming::default();
        assert_eq!(timing.total_us, 0);
        assert_eq!(timing.clear_us, 0);
        assert_eq!(timing.terrain_us, 0);
        assert_eq!(timing.resolve_us, 0);
    }

    #[test]
    fn test_pipeline_clears_buffer() {
        // Verify the pipeline clears the buffer (empty scene)
        let _config = RenderConfig {
            ascii_width: 4,
            ascii_height: 4,
        };
        let mut buf = SampleBuffer::new(4, 4);

        // Dirty a sample
        buf.sample_at_mut(5, 5).visual = 0xBEEF;

        // Run clear stage
        let t0 = Instant::now();
        buf.clear();
        let clear_us = t0.elapsed().as_micros() as u64;

        // Verify cleared
        assert_eq!(
            buf.sample_at(5, 5).visual,
            crate::render::sample_buffer::Sample::clear_state().visual
        );
        assert!(clear_us < 1_000_000, "Clear should complete quickly");
    }

    #[test]
    fn test_pipeline_mesh_branch_calls_render_mesh() {
        use crate::asset_loader::akm_mesh::{AkmFace, AkmMesh, AkmVertex};
        use crate::render::camera::GameCamera;
        use crate::render::sample_buffer::{Sample, spare_bits};
        use std::collections::HashMap;

        // Build a small AkmMesh with 1 triangle.
        // Vertices are placed directly in sample-buffer coordinates via
        // a custom view_tm, so we control exact pixel positions.
        let mesh = AkmMesh::new(
            vec![
                AkmVertex {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    r: 200,
                    g: 100,
                    b: 50,
                    alpha: 255,
                },
                AkmVertex {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                    r: 200,
                    g: 100,
                    b: 50,
                    alpha: 255,
                },
                AkmVertex {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                    r: 200,
                    g: 100,
                    b: 50,
                    alpha: 255,
                },
            ],
            vec![AkmFace {
                indices: [0, 1, 2],
                freestyle: false,
            }],
            vec![],
        );

        // Create a MeshRegistry with the mesh loaded under key "test_mesh"
        let mut loaded = HashMap::new();
        loaded.insert("test_mesh".to_string(), mesh);
        let registry = MeshRegistry {
            loaded,
            ..default()
        };

        // Larger buffer so the perspective-projected mesh fits comfortably.
        let ascii_w: u32 = 200;
        let ascii_h: u32 = 200;
        let mut buf = SampleBuffer::new(ascii_w, ascii_h);
        let buf_w = buf.width as i32;
        let buf_h = buf.height as i32;

        // Scale mesh up: vertices (0,0,0),(1,0,0),(0,1,0) -> (10,10,0),(60,10,0),(10,60,0).
        // Much larger ones are dropped by the rasterizer, as in C++.
        let instance_tm: [f64; 16] = [
            50.0, 0.0, 0.0, 0.0, 0.0, 50.0, 0.0, 0.0, 0.0, 0.0, 50.0, 0.0, 10.0, 10.0, 0.0, 1.0,
        ];

        // Camera behind the mesh looking toward +Y (yaw=0)
        let mut camera = GameCamera {
            pos: [0.0, -20.0, 0.0],
            yaw: 0.0,
            ..GameCamera::default()
        };
        camera.update(buf_w as f64, buf_h as f64);

        // Call render_mesh directly (same as pipeline Stage 3 would)
        let akm_mesh = registry.loaded.get("test_mesh").unwrap();
        render_meshes(
            &mut buf.samples,
            [buf_w, buf_h],
            &[(akm_mesh, &instance_tm)],
            &camera,
            None,
            false,
        );

        // Verify at least one sample was written by render_mesh.
        // Clear state also has MESH_FLAG (sky-blue), so we distinguish
        // rendered samples by checking height != CLEAR_HEIGHT.
        let rendered_samples = buf
            .samples
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT && (s.spare & spare_bits::MESH_FLAG) != 0)
            .count();
        assert!(
            rendered_samples > 0,
            "render_mesh must write at least one sample (height != CLEAR_HEIGHT), got 0 out of {}",
            buf.samples.len()
        );
    }
}
