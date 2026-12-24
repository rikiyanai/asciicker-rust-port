//! 6-stage rendering pipeline orchestrator.
//!
//! Executes the full rendering pipeline each frame:
//! CLEAR -> TERRAIN -> WORLD -> SHADOW -> REFLECTION -> RESOLVE
//!
//! Post-RESOLVE: deferred sprite blit (far-to-near).
//!
//! Per-stage timing is recorded in `PipelineTiming` for profiling.

use bevy::ecs::system::SystemParam;
use bevy::platform::time::Instant;
use bevy::prelude::*;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::WaterConfig;
use crate::render::assembly::{MeshRegistry, RuntimeMaterials};
use crate::render::camera::GameCamera;
use crate::render::config::RenderConfig;
use crate::render::debug_cells::{RenderDebugGrid, debug_flags};
use crate::render::effects::{self, Effects};
use crate::render::extended_cells::ExtendedCells;
use crate::render::math::mat4_mul_vec4;
use crate::render::mesh_shader::render_meshes;
use crate::render::parallel::{par_fill_cells, par_rows};
use crate::render::quantize::rgb2pal;
use crate::render::resolve::resolve_with_debug;
use crate::render::resolve_bridge::XTERM_256_PALETTE;
use crate::render::sample_buffer::SampleBuffer;
use crate::render::shape_vector::{
    FrameSamples, ShapeVectorAlphabetRegistry, ShapeVectorAnalyzer, ShapeVectorConfig,
    ShapeVectorDecision, ShapeVectorFrameStats, ShapeVectorMatcher, ShapeVectorMode,
    ShapeVectorSkipReason, optimize_glyph_colors,
};
use crate::render::spherical;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{
    Canvas, ProjectedSprite, SpriteQueue, SpriteRenderEntry, animate,
};
use crate::render::types::AnsiCell;
use crate::render::water;
use crate::terrain::RuntimeTerrain;
use crate::ui::UiCells;
use crate::world::RuntimeWorld;
use crate::world::instance::{Bbox, RuntimeInstance};

// ---------------------------------------------------------------------------
// PipelineTiming Resource
// ---------------------------------------------------------------------------

/// Per-stage timing data for the rendering pipeline (microseconds).
#[derive(Resource, Default, Debug, Clone)]
#[cfg_attr(
    feature = "inspector",
    derive(bevy_inspector_egui::prelude::InspectorOptions, Reflect)
)]
pub struct PipelineTiming {
    /// Stage 1: CLEAR duration in microseconds.
    pub clear_us: u64,
    /// Stage 2: TERRAIN duration in microseconds.
    pub terrain_us: u64,
    /// Stage 3: WORLD duration in microseconds.
    pub world_us: u64,
    /// Stage 4: SHADOW duration in microseconds.
    pub shadow_us: u64,
    /// Stage 5: REFLECTION duration in microseconds.
    pub reflection_us: u64,
    /// Stage 6: RESOLVE duration in microseconds.
    pub resolve_us: u64,
    /// Post-RESOLVE sprite blit duration in microseconds.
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

fn pack_rgb888_to_rgb555(rgb: [u8; 3]) -> u16 {
    let r = ((rgb[0] as u32 * 249 + 1014) >> 11) as u16;
    let g = ((rgb[1] as u32 * 249 + 1014) >> 11) as u16;
    let b = ((rgb[2] as u32 * 249 + 1014) >> 11) as u16;
    r | (g << 5) | (b << 10)
}

fn palette_contrast(fg_rgb: [u8; 3], bg_rgb: [u8; 3]) -> u16 {
    u16::from(fg_rgb[0].abs_diff(bg_rgb[0]))
        + u16::from(fg_rgb[1].abs_diff(bg_rgb[1]))
        + u16::from(fg_rgb[2].abs_diff(bg_rgb[2]))
}

fn choose_structural_fallback_glyph(
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
) -> Option<u8> {
    if !config.enable_structural_fallback || resolve_glyph != b' ' {
        return None;
    }
    if decision.skip_reason != Some(ShapeVectorSkipReason::DistanceThreshold) {
        return None;
    }
    let distance = decision.distance?;
    if distance > config.structural_fallback_distance_threshold {
        return None;
    }
    if palette_contrast(fg_rgb, bg_rgb) < config.structural_fallback_contrast_threshold {
        return None;
    }
    decision.candidate_glyph
}

fn choose_material_structural_fallback(
    sample_buffer: &SampleBuffer,
    materials: &[crate::render::material::Material],
    cell_x: usize,
    cell_y: usize,
) -> Option<u8> {
    let sx = (2 + 2 * cell_x) as u32;
    let sy = (2 + 2 * cell_y) as u32;
    let samples = [
        sample_buffer.sample_at(sx, sy),
        sample_buffer.sample_at(sx + 1, sy),
        sample_buffer.sample_at(sx, sy + 1),
        sample_buffer.sample_at(sx + 1, sy + 1),
    ];

    let mut dominant: Option<&crate::render::sample_buffer::Sample> = None;
    for sample in samples {
        if sample.height == crate::render::sample_buffer::Sample::CLEAR_HEIGHT {
            return None;
        }
        if sample.spare & crate::render::sample_buffer::spare_bits::MESH_FLAG != 0 {
            return None;
        }
        match dominant {
            Some(prev) if prev.height >= sample.height => {}
            _ => dominant = Some(sample),
        }
    }

    let sample = dominant?;
    let mat_idx = (sample.visual & 0x00FF) as usize;
    let elevation = structural_fallback_elevation(sample_buffer, sx, sy);
    let glyph = materials.get(mat_idx)?.lookup(elevation, sample.diffuse).gl;
    (glyph != b' ').then_some(glyph)
}

fn structural_fallback_elevation(sample_buffer: &SampleBuffer, sx: u32, sy: u32) -> u8 {
    let bit15 = |x: u32, y: u32| -> i32 {
        let sample = sample_buffer.sample_at(x, y);
        ((sample.visual >> 15) & 1) as i32
    };

    let e_lo = bit15(sx, sy - 1) + bit15(sx + 1, sy - 1);
    let e_hi = bit15(sx, sy + 1) + bit15(sx + 1, sy + 1);

    if e_lo <= 1 {
        if e_hi <= 1 { 3 } else { 2 }
    } else if e_hi <= 1 {
        0
    } else {
        1
    }
}

fn should_preserve_resolve_glyph(
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
) -> bool {
    if !config.enable_structural_fallback || resolve_glyph == b' ' {
        return false;
    }
    if decision.skip_reason.is_some() {
        return false;
    }
    let contrast = palette_contrast(fg_rgb, bg_rgb);
    if contrast < config.structural_fallback_contrast_threshold {
        return false;
    }

    if decision.glyph == Some(b' ') {
        return true;
    }

    if let (Some(glyph), Some(distance)) = (decision.glyph, decision.distance)
        && glyph != resolve_glyph
        && distance > config.distance_threshold * 0.5
    {
        return true;
    }

    false
}

fn is_shape_vector_semantic_gate_cell(resolve_cell: &AnsiCell) -> bool {
    resolve_cell.spare == 0xFE
}

#[allow(clippy::too_many_arguments)]
fn choose_final_glyph(
    sample_buffer: &SampleBuffer,
    materials: &[crate::render::material::Material],
    cell_x: usize,
    cell_y: usize,
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    config: &ShapeVectorConfig,
    semantic_gate: bool,
) -> (u8, bool, bool) {
    if config.mode == ShapeVectorMode::OriginalOnly {
        return (resolve_glyph, false, true);
    }

    if config.mode == ShapeVectorMode::HarriPriority {
        return (decision.glyph.unwrap_or(resolve_glyph), false, false);
    }

    if semantic_gate {
        return (resolve_glyph, false, true);
    }

    if should_preserve_resolve_glyph(decision, resolve_glyph, fg_rgb, bg_rgb, config) {
        return (resolve_glyph, true, false);
    }

    let glyph = choose_structural_fallback_glyph(decision, resolve_glyph, fg_rgb, bg_rgb, config)
        .or_else(|| {
            if decision.skip_reason == Some(ShapeVectorSkipReason::DistanceThreshold)
                && resolve_glyph == b' '
                && palette_contrast(fg_rgb, bg_rgb) >= config.structural_fallback_contrast_threshold
            {
                choose_material_structural_fallback(sample_buffer, materials, cell_x, cell_y)
            } else {
                None
            }
        })
        .unwrap_or_else(|| decision.glyph.unwrap_or(resolve_glyph));
    (glyph, false, false)
}

#[allow(clippy::too_many_arguments)]
fn choose_final_colors(
    frame: Option<&FrameSamples>,
    cell_x: usize,
    cell_y: usize,
    decision: &ShapeVectorDecision,
    resolve_glyph: u8,
    final_glyph: u8,
    resolve_fg_rgb: [u8; 3],
    resolve_bg_rgb: [u8; 3],
    preserved_resolve: bool,
    semantic_gate: bool,
) -> ([u8; 3], [u8; 3]) {
    if preserved_resolve || semantic_gate {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    let Some(selected_glyph) = decision.glyph else {
        return (resolve_fg_rgb, resolve_bg_rgb);
    };
    if selected_glyph != final_glyph || final_glyph == resolve_glyph {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    let Some((opt_fg, opt_bg)) =
        frame.and_then(|frame| optimize_glyph_colors(frame, cell_x, cell_y, final_glyph))
    else {
        return (resolve_fg_rgb, resolve_bg_rgb);
    };

    let fg_pal = rgb2pal(opt_fg);
    let bg_pal = rgb2pal(opt_bg);
    if fg_pal == bg_pal {
        return (resolve_fg_rgb, resolve_bg_rgb);
    }

    (
        XTERM_256_PALETTE[fg_pal as usize],
        XTERM_256_PALETTE[bg_pal as usize],
    )
}

/// Final look of one cell after glyph selection.
#[derive(Clone, Copy, Default)]
struct FinalCell {
    glyph: u8,
    fg: [u8; 3],
    bg: [u8; 3],
    preserved_resolve: bool,
    semantic_gate: bool,
}

fn apply_player_shadow(
    samples: &mut [crate::render::sample_buffer::Sample],
    dw: i32,
    dh: i32,
    ascii_width: u32,
    camera: &GameCamera,
    materials: &[crate::render::material::Material],
) {
    let shadow_center_x = ascii_width as i32 + 1 + camera.scene_shift[0] * 2;
    let left = (shadow_center_x - 5).max(0);
    let right = (shadow_center_x + 5).min(dw - 1);
    let player_z = camera.pos[2];
    let hc = crate::asset_loader::constants::HEIGHT_CELLS as f64;

    for y in 0..dh {
        for x in left..=right {
            let idx = (x + y * dw) as usize;
            let sample = &mut samples[idx];
            if (sample.height - player_z).abs() > 64.0 {
                continue;
            }

            let world = mat4_mul_vec4(
                &camera.inv_tm,
                [x as f64, y as f64, sample.height as f64, 1.0],
            );
            let dx = world[0] / hc - camera.pos[0] as f64;
            let dy = world[1] / hc - camera.pos[1] as f64;
            let sq_xy = dx * dx + dy * dy;
            if sq_xy > 2.0 {
                continue;
            }

            let mut dz = (2.0 * (player_z as f64 - sample.height as f64) + 2.0 * sq_xy) as i32;
            if dz < 180 {
                dz = 180;
            }
            if dz > 180 {
                dz = 255;
            }

            if sample.spare & crate::render::sample_buffer::spare_bits::MESH_FLAG != 0 {
                sample.diffuse = ((sample.diffuse as u16 * dz as u16) / 255) as u8;
                continue;
            }

            let mat_idx = (sample.visual & 0x00FF) as usize;
            let Some(material) = materials.get(mat_idx) else {
                continue;
            };
            // C++ takes the shade from the material word, not from the light.
            let shade = ((sample.visual >> 8) & 0x7F).min(15) as usize;
            let bg_rgb = material.shade[1][shade].bg;
            sample.visual = pack_rgb888_to_rgb555(bg_rgb);
            sample.spare |= crate::render::sample_buffer::spare_bits::MESH_FLAG;
            sample.spare &= !(crate::render::sample_buffer::spare_bits::GRID
                | crate::render::sample_buffer::spare_bits::WIREFRAME);
            sample.diffuse = dz as u8;
        }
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

/// The 6-stage rendering pipeline system.
///
/// Runs each frame in PostUpdate (after character sprites are pushed). Stages:
/// 1. CLEAR: memcpy-clear the SampleBuffer
/// 2. TERRAIN: rasterize visible terrain patches (real TerrainShader)
/// 3. WORLD: rasterize visible mesh instances (real MeshShader) + queue sprites
/// 4. SHADOW: stub (future)
/// 5. REFLECTION: re-render below water plane with flipped view matrix
/// 6. RESOLVE: downsample SampleBuffer to AsciiCellGrid with water ripple
///
/// Post-RESOLVE: sort and blit deferred sprites.
///
/// Performance escape hatches (activate if frame budget exceeded):
/// 1. Resolution scaling: reduce RenderConfig ascii_width/ascii_height
/// 2. Shadow skip: skip terrain shadow computation at load time
/// 3. Tighter frustum: reduce far plane distance
/// 4. LOD (future): skip distant terrain patches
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
    (mut debug_grid, extended_cells): (ResMut<RenderDebugGrid>, Option<ResMut<ExtendedCells>>),
) {
    let frame_start = Instant::now();
    let OutputParams {
        grid: mut cell_grid,
        ui,
    } = output;

    // STEP 1: Sync RenderConfig with AsciiCellGrid on window resize.
    // handle_window_resize (output/mod.rs) updates AsciiCellGrid but not RenderConfig.
    if config.ascii_width != cell_grid.width || config.ascii_height != cell_grid.height {
        config.ascii_width = cell_grid.width;
        config.ascii_height = cell_grid.height;
    }

    // STEP 2: Buffer resize (exclusive &mut SampleBuffer borrow).
    ensure_buffer_size(&mut sample_buffer, &config);
    // Borrow DROPPED here.

    // STEP 3: Stage 1 CLEAR
    let t0 = Instant::now();
    sample_buffer.clear();
    timing.clear_us = t0.elapsed().as_micros() as u64;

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

    // STEP 4: Destructure for render stages (field borrows)
    // Read width/height BEFORE taking &mut samples to avoid borrow conflict.
    let buf_w = sample_buffer.width as i32;
    let buf_h = sample_buffer.height as i32;
    if let Some(view) = sphere_view {
        let t1 = Instant::now();
        spherical::draw(
            view,
            &camera,
            &mut sample_buffer,
            &terrain,
            &world_data,
            &mesh_registry,
            &placed,
            water_surface,
        );
        timing.world_us = t1.elapsed().as_micros() as u64;
    } else {
        let buf = &mut sample_buffer.samples;

        // Stage 2: TERRAIN (real rasterization with frustum culling)
        let t1 = Instant::now();
        let water_z = (water_level > f32::NEG_INFINITY).then_some(water_level);
        let mut patches = Vec::new();
        let planes = camera.planes_above_water(water_level);
        terrain.query_visible(&planes, |patch| patches.push(patch));
        crate::render::terrain_shader::render_patches(
            buf, buf_w, buf_h, &patches, &camera, water_z, false,
        );
        timing.terrain_us = t1.elapsed().as_micros() as u64;

        // Stage 3: WORLD (meshes; sprites follow after RESOLVE)
        let t2 = Instant::now();

        let mut meshes = Vec::new();
        for instance in world_data.query_visible(&planes) {
            if let RuntimeInstance::Mesh { mesh_id, tm, .. } = instance
                && let Some(mesh) = mesh_registry.loaded.get(mesh_id)
            {
                meshes.push((mesh, tm));
            }
        }
        meshes.extend(&placed);
        render_meshes(buf, [buf_w, buf_h], &meshes, &camera, water_z, false);
        timing.world_us = t2.elapsed().as_micros() as u64;

        // Stage 4: SHADOW (player blob shadow, ported from C++ Stage 4)
        let t3 = Instant::now();
        if let Some(mats) = materials.as_ref() {
            apply_player_shadow(buf, buf_w, buf_h, config.ascii_width, &camera, &mats.0);
        }
        timing.shadow_us = t3.elapsed().as_micros() as u64;
    } // mutable borrow of sample_buffer.samples ENDS here

    // Stage 5: REFLECTION (water)
    let t4 = Instant::now();
    if water_level > f32::NEG_INFINITY {
        water::render_water_reflections(
            &mut sample_buffer,
            &terrain,
            &world_data,
            &mesh_registry,
            &placed,
            &camera,
            water_level,
        );
    }
    timing.reflection_us = t4.elapsed().as_micros() as u64;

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

    // STEP 5: Stage 6 RESOLVE
    // R19-F02/F09 FIX: 3-step split -- resolve -> water ripple -> RGBA conversion.
    // DO NOT call resolve_to_grid as single function (ripple must run between
    // resolve and RGBA conversion, in the palette-index domain).
    let t5 = Instant::now();
    let mut resolve_buf = Vec::new();
    if let Some(mats) = materials.as_ref() {
        let ascii_w = config.ascii_width as usize;
        let ascii_h = config.ascii_height as usize;
        let dw = sample_buffer.width as i32;
        let dh = sample_buffer.height as i32;
        resolve_buf.resize(ascii_w * ascii_h, AnsiCell::default());
        debug_grid.ensure_size(ascii_w as u32, ascii_h as u32);
        shape_vector_stats.begin_frame(ascii_w * ascii_h);

        // Step 1: resolve() fills resolve_buf with xterm-256 palette AnsiCells
        resolve_with_debug(
            &sample_buffer.samples,
            dw,
            dh,
            ascii_w as i32,
            ascii_h as i32,
            &mats.0,
            &mut resolve_buf,
            &mut debug_grid.cells,
            water_level,
        );

        if sphere_view.is_some() {
            spherical::flip_glyphs(&mut resolve_buf, ascii_w, &sample_buffer);
        }

        // Step 2: Water ripple modifies palette indices BEFORE RGBA conversion
        if water_level > f32::NEG_INFINITY {
            water::apply_water_ripple_pass(
                &sample_buffer.samples,
                &mut resolve_buf,
                ascii_w as i32,
                &camera,
                water_level,
                water_config.ripple_time,
                &mut debug_grid.cells,
            );
        }

        // Step 3: Glyph selection + RGBA conversion to cell_grid.
        // Matching (3a) and coloring (3b) are pure and run in parallel; stats and
        // output (3c) are sequential.
        let config = &*shape_vector_config;
        let use_shapes =
            shape_vec_matcher.is_some() && config.mode != ShapeVectorMode::OriginalOnly;
        let is_gated = |cell: &AnsiCell| {
            config.mode == ShapeVectorMode::Combined && is_shape_vector_semantic_gate_cell(cell)
        };
        let frame = use_shapes.then(|| FrameSamples::new(&sample_buffer, &mats.0));
        let mut decisions = vec![ShapeVectorDecision::resolve_fallback(); ascii_w * ascii_h];

        if let (Some(mut matcher), Some(frame)) = (shape_vec_matcher, frame.as_ref()) {
            let alphabet = shape_vector_alphabets.get(config.alphabet);
            if matcher.active_alphabet() != config.alphabet {
                matcher.rebuild_from_alphabet(config.alphabet, alphabet);
            }

            // 3a: sample and match every cell that is not gated.
            let analyzer = ShapeVectorAnalyzer::new(
                &sample_buffer,
                frame,
                alphabet,
                config,
                &matcher,
                water_level,
            );
            par_rows(&mut decisions, ascii_w, 2, |first_row, rows| {
                for (i, row) in rows.chunks_exact_mut(ascii_w).enumerate() {
                    let cy = first_row + i;
                    analyzer.analyze_row(cy, row, |cx| is_gated(&resolve_buf[cy * ascii_w + cx]));
                }
            });
        }

        // 3b: final glyph and colors.
        let mut finals = vec![FinalCell::default(); ascii_w * ascii_h];
        par_fill_cells(&mut finals, ascii_w, |cx, cy| {
            let i = cy * ascii_w + cx;
            let cell = &resolve_buf[i];
            let decision = &decisions[i];
            let resolve_fg_rgb = XTERM_256_PALETTE[cell.fg as usize];
            let resolve_bk_rgb = XTERM_256_PALETTE[cell.bk as usize];
            let (glyph, preserved_resolve, semantic_gate) = choose_final_glyph(
                &sample_buffer,
                &mats.0,
                cx,
                cy,
                decision,
                cell.gl,
                resolve_fg_rgb,
                resolve_bk_rgb,
                config,
                is_gated(cell),
            );
            let (fg, bg) = choose_final_colors(
                frame.as_ref(),
                cx,
                cy,
                decision,
                cell.gl,
                glyph,
                resolve_fg_rgb,
                resolve_bk_rgb,
                preserved_resolve,
                semantic_gate,
            );
            FinalCell {
                glyph,
                fg,
                bg,
                preserved_resolve,
                semantic_gate,
            }
        });

        // 3c: stats, debug flags and output, in cell order.
        for (i, (final_cell, decision)) in finals.iter().zip(&decisions).enumerate() {
            let FinalCell { glyph, fg, bg, .. } = *final_cell;
            let resolve_glyph = resolve_buf[i].gl;
            let mut flags = 0;
            if glyph != resolve_glyph {
                flags |= debug_flags::SHAPE_VECTOR_OVERRIDE;
            }
            if final_cell.preserved_resolve {
                flags |= debug_flags::SHAPE_PRESERVED_RESOLVE;
            }
            if final_cell.semantic_gate {
                flags |= debug_flags::SHAPE_GATED_SEMANTIC;
                shape_vector_stats.semantic_gate_cells += 1;
            }
            shape_vector_stats.note_selection(*decision, resolve_glyph, glyph, fg, bg);
            flags |= match decision.skip_reason {
                Some(ShapeVectorSkipReason::Clear) => debug_flags::SHAPE_SKIP_CLEAR,
                Some(ShapeVectorSkipReason::Underwater) => debug_flags::SHAPE_SKIP_UNDERWATER,
                Some(ShapeVectorSkipReason::DistanceThreshold) => debug_flags::SHAPE_SKIP_THRESHOLD,
                None => 0,
            };
            if decision.glyph.is_none() {
                flags |= if glyph == b' ' {
                    debug_flags::SHAPE_FALLBACK_SPACE
                } else {
                    debug_flags::SHAPE_FALLBACK_STRUCTURAL
                };
            }
            if glyph == b' ' && (bg != [0, 0, 0] || fg != bg) {
                flags |= debug_flags::SHAPE_COLORED_SPACE;
            }
            let debug_cell = &mut debug_grid.cells[i];
            debug_cell.flags |= flags;
            debug_cell.shape_distance = decision.distance.unwrap_or(0.0);
            debug_cell.resolve_glyph = resolve_glyph as u16;
            debug_cell.final_glyph = glyph as u16;

            cell_grid.char_indices[i] = glyph as u16;
            cell_grid.fg_colors[i] = [fg[0], fg[1], fg[2], 255];
            cell_grid.bg_colors[i] = [bg[0], bg[1], bg[2], 255];
        }
        if let Some(mut extended_cells) = extended_cells {
            extended_cells.collect(&sample_buffer, &mats.0, &cell_grid);
        }
    }
    timing.resolve_us = t5.elapsed().as_micros() as u64;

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

    // STEP 6: Post-RESOLVE Deferred Sprite Blit
    let t6 = Instant::now();
    let mut entries: Vec<_> = sprites.queue.drain().collect();
    if !resolve_buf.is_empty() {
        let time_us = sprites
            .time
            .as_ref()
            .map_or(0, |time| time.elapsed().as_micros() as u64);
        let first_world_sprite = entries.len();
        let bounds = queue_world_sprites(&world_data, time_us, &sprites.registry, &mut entries);
        let mirrored = (water_level > f32::NEG_INFINITY).then(|| camera.reflected(water_level));
        let passes = [
            Some((&*camera, None)),
            mirrored.as_ref().map(|mirror| (mirror, Some(water_level))),
        ];
        let mut visible = Vec::new();
        for (camera, mirror) in passes.into_iter().flatten() {
            let planes = camera.planes_above_water(water_level);
            for (i, entry) in entries.iter().enumerate() {
                let is_culled = i >= first_world_sprite
                    && !RuntimeWorld::bbox_inside_frustum(bounds[i - first_world_sprite], &planes);
                if !is_culled && let Some(atlas) = sprites.registry.loaded.get(&entry.sprite_name) {
                    visible.extend(ProjectedSprite::new(entry, atlas, camera, mirror));
                }
            }
        }
        // Sprites are as far away as their reflections, which go below them.
        visible.sort_by(|a, b| {
            let order = b.dist.total_cmp(&a.dist);
            order.then(b.is_reflection.cmp(&a.is_reflection))
        });

        let raptures = sprites.effects.as_ref().map_or(&[][..], |e| &e.raptures);
        let bolts = sprites.effects.as_ref().map_or(&[][..], |e| &e.bolts);
        let mut canvas = Canvas {
            cells: &mut resolve_buf,
            width: config.ascii_width as usize,
            samples: &mut sample_buffer,
            drawn: Vec::new(),
        };
        for bolt in bolts {
            effects::draw_bolt(&mut canvas, &camera, bolt);
        }
        let before_sprites = (!raptures.is_empty()).then(|| canvas.cells.to_vec());
        for sprite in &visible {
            sprite.blit(&mut canvas, water_level);
        }
        if let Some(before_sprites) = before_sprites {
            for rapture in raptures {
                effects::draw_beam(&mut canvas, &camera, rapture, &before_sprites);
            }
        }
        if let Some(saucer) = sprites.registry.loaded.get(effects::SAUCER) {
            for rapture in raptures {
                effects::draw_saucer(&mut canvas, &camera, rapture, saucer, water_level);
            }
        }
        for sprite in &visible {
            effects::draw_health_bar(&mut canvas, sprite);
        }
        for i in canvas.drawn {
            let cell = resolve_buf[i];
            let rgba = |color: u8| {
                let [r, g, b] = XTERM_256_PALETTE[color as usize];
                [r, g, b, 255]
            };
            cell_grid.char_indices[i] = cell.gl as u16;
            cell_grid.fg_colors[i] = rgba(cell.fg);
            cell_grid.bg_colors[i] = rgba(cell.bk);
            debug_grid.cells[i].final_glyph = cell.gl as u16;
        }
        if let Some(mut ui) = ui {
            ui.load_world(config.ascii_width, resolve_buf);
        }
    }
    timing.sprite_us = t6.elapsed().as_micros() as u64;
    timing.total_us = frame_start.elapsed().as_micros() as u64;
}

/// Where the picture goes.
#[derive(SystemParam)]
pub struct OutputParams<'w> {
    grid: ResMut<'w, AsciiCellGrid>,
    /// The same picture as palette cells, for the interface to draw on.
    ui: Option<ResMut<'w, UiCells>>,
}

/// The sprites to draw and the data they need.
#[derive(SystemParam)]
pub struct SpriteParams<'w> {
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

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::material::test_materials;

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
    fn test_apply_player_shadow_darkens_mesh_diffuse() {
        let materials = test_materials();
        let config = RenderConfig {
            ascii_width: 10,
            ascii_height: 8,
        };
        let mut camera = GameCamera::default();
        let dw = config.sample_width() as f64;
        let dh = config.sample_height() as f64;
        camera.update(dw, dh);
        camera.extract_frustum_planes(dw, dh);

        let mut buf = SampleBuffer::new(config.ascii_width, config.ascii_height);
        let sx = config.ascii_width + 1;
        let sy = config.sample_height() / 2;
        *buf.sample_at_mut(sx, sy) = crate::render::sample_buffer::Sample {
            visual: 0x7FFF,
            diffuse: 255,
            spare: crate::render::sample_buffer::spare_bits::MESH_FLAG,
            height: camera.pos[2],
        };

        apply_player_shadow(
            &mut buf.samples,
            buf.width as i32,
            buf.height as i32,
            config.ascii_width,
            &camera,
            &materials,
        );

        assert!(
            buf.sample_at(sx, sy).diffuse < 255,
            "Shadowed mesh sample should have reduced diffuse"
        );
    }

    #[test]
    fn test_apply_player_shadow_converts_terrain_to_rgb_mesh() {
        let materials = test_materials();
        let config = RenderConfig {
            ascii_width: 10,
            ascii_height: 8,
        };
        let mut camera = GameCamera::default();
        let dw = config.sample_width() as f64;
        let dh = config.sample_height() as f64;
        camera.update(dw, dh);
        camera.extract_frustum_planes(dw, dh);

        let mut buf = SampleBuffer::new(config.ascii_width, config.ascii_height);
        let sx = config.ascii_width + 1;
        let sy = config.sample_height() / 2;
        *buf.sample_at_mut(sx, sy) = crate::render::sample_buffer::Sample {
            visual: 1,
            diffuse: 200,
            spare: crate::render::sample_buffer::spare_bits::GRID
                | crate::render::sample_buffer::spare_bits::WIREFRAME,
            height: camera.pos[2],
        };

        apply_player_shadow(
            &mut buf.samples,
            buf.width as i32,
            buf.height as i32,
            config.ascii_width,
            &camera,
            &materials,
        );

        let sample = buf.sample_at(sx, sy);
        assert_ne!(sample.visual, 1);
        assert_ne!(
            sample.spare & crate::render::sample_buffer::spare_bits::MESH_FLAG,
            0
        );
        assert_eq!(
            sample.spare
                & (crate::render::sample_buffer::spare_bits::GRID
                    | crate::render::sample_buffer::spare_bits::WIREFRAME),
            0
        );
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
        let mesh = AkmMesh {
            vertices: vec![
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
            faces: vec![AkmFace {
                indices: [0, 1, 2],
                freestyle: false,
            }],
            edges: vec![],
        };

        // Create a MeshRegistry with the mesh loaded under key "test_mesh"
        let mut loaded = HashMap::new();
        loaded.insert("test_mesh".to_string(), mesh);
        let registry = MeshRegistry { loaded };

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

    #[test]
    fn test_choose_final_glyph_preserves_structural_resolve_when_match_is_space() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b' '),
            candidate_glyph: Some(b' '),
            distance: Some(0.0008),
            skip_reason: None,
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b',',
            [255, 255, 153],
            [0, 102, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b',');
        assert!(preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_final_glyph_uses_candidate_for_threshold_space_fallback() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: None,
            candidate_glyph: Some(b'#'),
            distance: Some(0.12),
            skip_reason: Some(ShapeVectorSkipReason::DistanceThreshold),
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b' ',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b'#');
        assert!(!preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_material_structural_fallback_uses_dominant_material_glyph() {
        let mut buf = SampleBuffer::new(1, 1);
        for &(x, y) in &[(2u32, 2u32), (3, 2), (2, 3), (3, 3)] {
            let sample = buf.sample_at_mut(x, y);
            sample.height = 10.0;
            sample.visual = 1;
            sample.diffuse = 128;
            sample.spare = 0;
        }

        let mut mats = vec![crate::render::material::Material::default(); 2];
        mats[1].shade[3][7].gl = b',';

        assert_eq!(
            choose_material_structural_fallback(&buf, &mats, 0, 0),
            Some(b',')
        );
    }

    #[test]
    fn test_choose_material_structural_fallback_uses_computed_elevation() {
        let mut buf = SampleBuffer::new(1, 1);
        for &(x, y) in &[(2u32, 2u32), (3, 2), (2, 3), (3, 3)] {
            let sample = buf.sample_at_mut(x, y);
            sample.height = 10.0;
            sample.visual = 1;
            sample.diffuse = 128;
            sample.spare = 0;
        }
        // Above row bit15 clear, bottom row bit15 set -> elevation 2.
        buf.sample_at_mut(2, 3).visual = 0x8001;
        buf.sample_at_mut(3, 3).visual = 0x8001;

        let mut mats = vec![crate::render::material::Material::default(); 2];
        mats[1].shade[3][7].gl = b',';
        mats[1].shade[2][7].gl = b'^';

        assert_eq!(
            choose_material_structural_fallback(&buf, &mats, 0, 0),
            Some(b'^')
        );
    }

    #[test]
    fn test_choose_final_glyph_preserves_resolve_for_low_confidence_structural_swap() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.06),
            skip_reason: None,
        };

        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b',',
            [255, 255, 153],
            [0, 102, 0],
            &config,
            false,
        );

        assert_eq!(glyph, b',');
        assert!(preserved);
        assert!(!gated);
    }

    #[test]
    fn test_choose_final_glyph_gates_silhouette_cells() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b'-',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, b'-');
        assert!(!preserved);
        assert!(gated);
    }

    #[test]
    fn test_choose_final_glyph_gates_mixed_auto_mat_reflection_cells() {
        let config = ShapeVectorConfig::default();
        let decision = ShapeVectorDecision {
            glyph: Some(b'%'),
            candidate_glyph: Some(b'%'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            0xDE,
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, 0xDE);
        assert!(!preserved);
        assert!(gated);
    }

    #[test]
    fn test_choose_final_glyph_harri_priority_bypasses_semantic_gate() {
        let config = ShapeVectorConfig {
            mode: ShapeVectorMode::HarriPriority,
            ..ShapeVectorConfig::default()
        };
        let decision = ShapeVectorDecision {
            glyph: Some(b'/'),
            candidate_glyph: Some(b'/'),
            distance: Some(0.001),
            skip_reason: None,
        };
        let (glyph, preserved, gated) = choose_final_glyph(
            &SampleBuffer::new(1, 1),
            &[],
            0,
            0,
            &decision,
            b'-',
            [255, 255, 255],
            [0, 0, 0],
            &config,
            true,
        );

        assert_eq!(glyph, b'/');
        assert!(!preserved);
        assert!(!gated);
    }
}
