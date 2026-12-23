//! Water reflection rendering and Perlin ripple effect.
//!
//! Port of C++ render.cpp Stage 5 (lines 3266-3374) for water reflections
//! and lines 3860-3903 for Perlin ripple color shift.
//!
//! Two public functions:
//! - `render_water_reflections`: Re-runs terrain+world rendering with flipped
//!   view matrix below water plane, producing reflected geometry in SampleBuffer.
//! - `apply_water_ripple_pass`: Applies Perlin noise color shifts to all water
//!   cells in the resolve buffer (xterm-256 palette domain).

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::render::assembly::MeshRegistry;
use crate::render::camera::GameCamera;
use crate::render::debug_cells::{RenderDebugCell, debug_flags};
use crate::render::math::mat4_mul_vec4;
use crate::render::mesh_shader::render_meshes;
use crate::render::parallel::par_rows2;
use crate::render::perlin::octave_noise;
use crate::render::sample_buffer::{Sample, SampleBuffer, spare_bits};
use crate::render::terrain_shader::render_patches;
use crate::render::types::AnsiCell;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;
use crate::world::bsp::VisibleInstance;
use crate::world::instance::RuntimeInstance;

/// Render the world mirrored about the water plane into the water area.
///
/// Port of C++ render_scene.cpp stage 5. The lake bed was not drawn by the
/// terrain pass, so mirrored geometry lands on samples that are still clear and
/// marks them with `REFLECTION`. Where nothing is mirrored, plain water remains.
/// `placed` are meshes that do not belong to the map.
pub fn render_water_reflections(
    sample_buffer: &mut SampleBuffer,
    terrain: &RuntimeTerrain,
    world: &RuntimeWorld,
    mesh_registry: &MeshRegistry,
    placed: &[(&AkmMesh, &[f64; 16])],
    camera: &GameCamera,
    water_z: f32,
) {
    let size = [sample_buffer.width as i32, sample_buffer.height as i32];
    let camera = camera.reflected(water_z);

    let mut patches = Vec::new();
    let planes = camera.planes_above_water(water_z);
    terrain.query_visible(&planes, |patch| patches.push(patch));
    render_patches(
        &mut sample_buffer.samples,
        size[0],
        size[1],
        &patches,
        &camera,
        Some(water_z),
        true,
    );

    let camera_pos = camera.pos.map(f64::from);
    let meshes: Vec<_> = world
        .query_visible(&planes, camera_pos)
        .into_iter()
        .filter_map(|visible| {
            let VisibleInstance::Mesh(id) = visible else {
                return None;
            };
            let RuntimeInstance::Mesh { mesh_id, tm, .. } = world.instances.get(id.0)? else {
                return None;
            };
            Some((mesh_registry.loaded.get(mesh_id)?, tm))
        })
        .chain(placed.iter().copied())
        .collect();
    render_meshes(
        &mut sample_buffer.samples,
        size,
        &meshes,
        &camera,
        Some(water_z),
        true,
    );
}

/// How fast the noise evolves. C++ advances it by 0.02 per 16666 microseconds.
const NOISE_PER_SECOND: f64 = 0.02 / 0.016666;

/// Animate the water surface with Perlin noise color shifts.
///
/// Port of the C++ water pass in render_resolve.cpp. Applies to every cell whose
/// four samples all lie below the water: reflections as well as open water. The
/// noise is sampled where the cell meets the water plane, so waves stay put when
/// the camera moves.
///
/// # Arguments
/// * `samples` - Sample buffer the cells were resolved from
/// * `cells` - Resolve buffer (AnsiCell with xterm-256 palette indices)
/// * `grid_w` - ASCII grid width
/// * `camera` - Camera the frame was rendered with
/// * `water_z` - Water surface height
/// * `time` - Animation time for noise offset
pub fn apply_water_ripple_pass(
    samples: &[Sample],
    cells: &mut [AnsiCell],
    grid_w: i32,
    camera: &GameCamera,
    water_z: f32,
    time: f32,
    debug_cells: &mut [RenderDebugCell],
) {
    let surface = WaterPlane::new(camera, water_z);
    let time = time as f64 * NOISE_PER_SECOND;
    let grid_w = grid_w as usize;
    let sample_w = 2 * grid_w + 4;
    par_rows2(cells, debug_cells, grid_w, 4, |first_row, cells, debug| {
        for (i, (cell, debug)) in cells.iter_mut().zip(debug).enumerate() {
            let (cx, cy) = (i % grid_w, first_row + i / grid_w);
            // Skip the 2-sample border
            let corner = (2 + 2 * cy) * sample_w + 2 + 2 * cx;
            let block = [corner, corner + 1, corner + sample_w, corner + sample_w + 1];
            if !block.iter().all(|&i| samples[i].height < water_z)
                || block
                    .iter()
                    .any(|&i| samples[i].spare & spare_bits::WIREFRAME != 0)
            {
                continue;
            }
            let Some([x, y]) = surface.unproject([2 * cx, 2 * cy].map(|v| v as f32)) else {
                cell.gl = b' '; // beyond the horizon
                continue;
            };
            if ripple_cell(cell, octave_noise([x * 0.05, y * 0.05, time])) {
                debug.flags |= debug_flags::APPLIED_RIPPLE;
            }
        }
    });
}

/// Maps screen positions back onto the water plane, in render-space units.
///
/// Uses the formulas and single precision of the C++ resolve stage: waves have hard
/// edges, so rounding decides on which side a cell falls.
enum WaterPlane {
    Parallel {
        inv_tm: [f64; 16],
        water_z: f64,
    },
    Perspective {
        view_ofs: [f32; 2],
        /// Coefficients of x, y and 1.
        x: [f32; 3],
        y: [f32; 3],
        w: [f32; 3],
    },
}

impl WaterPlane {
    fn new(camera: &GameCamera, water_z: f32) -> Self {
        let water_z = water_z as f64;
        if !camera.perspective {
            return Self::Parallel {
                inv_tm: camera.inv_tm,
                water_z,
            };
        }
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| camera.mul[i]);
        let [px, py] = [camera.view_pos[0], camera.view_pos[1]].map(f64::from);
        let [dx, dy] = [camera.view_dir[0], camera.view_dir[1]].map(f64::from);
        let [ox, oy] = camera.view_ofs.map(f64::from);
        // Screen offset of the plane, relative to the vanishing point.
        let tx = camera.view_tm[12] - ox;
        let ty = camera.view_tm[13] + camera.mul[5] * water_z - oy;
        let single = |row: [f64; 3]| row.map(|v| v as f32);
        Self::Perspective {
            view_ofs: camera.view_ofs,
            x: single([
                px * d * dx + dy * (py * d + ty),
                -(px * c * dx + dy * (py * c + tx)),
                d * tx - c * ty,
            ]),
            y: single([
                -(py * b * dy + dx * (px * b + ty)),
                py * a * dy + dx * (px * a + tx),
                a * ty - b * tx,
            ]),
            w: single([dx * d - dy * b, dy * a - dx * c, b * c - a * d]),
        }
    }

    /// `None` if the view ray through `screen` misses the plane in front of the camera.
    fn unproject(&self, screen: [f32; 2]) -> Option<[f64; 2]> {
        match self {
            Self::Parallel { inv_tm, water_z } => {
                let [sx, sy] = screen.map(f64::from);
                let world = mat4_mul_vec4(inv_tm, [sx, sy, *water_z, 1.0]);
                Some([world[0].round(), world[1].round()])
            }
            Self::Perspective { view_ofs, x, y, w } => {
                let (sx, sy) = (screen[0] - view_ofs[0], screen[1] - view_ofs[1]);
                let w = sx * w[0] + sy * w[1] + w[2];
                if w >= 0.0 {
                    return None;
                }
                let scale = 1.0 / w;
                Some([x, y].map(|row| (scale * (row[2] + row[0] * sx + row[1] * sy)) as f64))
            }
        }
    }
}

/// Shift a cell's foreground one palette step lighter or darker.
///
/// `noise` is in `[0, 1]`. Returns whether the cell changed.
fn ripple_cell(cell: &mut AnsiCell, noise: f64) -> bool {
    // C++ runs these two checks in sequence, so both extremes end up at -2.
    let mut id = (noise * 5.0) as i32 - 2;
    if id < -1 {
        id = 2;
    }
    if id > 1 {
        id = -2;
    }
    if id == 0 || !(16..=231).contains(&cell.fg) {
        return false; // Only the 6x6x6 color cube can be shifted
    }

    let mut rest = cell.fg as i32 - 16;
    let red = rest / 36;
    rest -= red * 36;
    let green = rest / 6;
    // R19-F07: C++ subtracts `red * 6` where `green * 6` was meant.
    // Replicated on purpose for visual fidelity with the C++ engine.
    let blue = rest - red * 6;

    const RED_GREEN: u8 = 36 + 6;
    if id > 0 {
        if red == 5 || green == 5 {
            return false;
        }
        cell.fg += RED_GREEN + (blue < 5) as u8;
    } else {
        if red == 0 || green == 0 {
            return false;
        }
        cell.fg -= RED_GREEN + (blue > 0) as u8;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::math::project_vertex;

    const WATER_Z: f32 = 55.0;
    const SIZE: [i32; 2] = [484, 274];

    fn camera(yaw: f32) -> GameCamera {
        let mut camera = GameCamera {
            pos: [12.0, -7.0, 90.0],
            yaw,
            ..Default::default()
        };
        camera.update(SIZE[0] as f64, SIZE[1] as f64);
        camera.extract_frustum_planes(SIZE[0] as f64, SIZE[1] as f64);
        camera
    }

    fn cell(fg: u8) -> AnsiCell {
        AnsiCell {
            fg,
            bk: 16,
            gl: b'#',
            spare: 0xFF,
        }
    }

    #[test]
    fn reflected_camera_sees_mirrored_points() {
        for yaw in [0.0, 45.0, 200.0] {
            let camera = camera(yaw);
            let mirrored = camera.reflected(WATER_Z);
            for z in [55.0, 80.0, 300.0] {
                let project =
                    |camera, z| project_vertex([40.0, 10.0, z], camera, SIZE[0], SIZE[1]).unwrap();
                let reflected = project(&mirrored, z);
                let expected = project(&camera, 2.0 * WATER_Z as f64 - z);
                // One pixel of slack: both sides round after floating-point work.
                for axis in 0..3 {
                    assert!(
                        (reflected[axis] - expected[axis]).abs() <= 1,
                        "yaw {yaw} z {z}: {reflected:?} vs {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn reflected_frustum_accepts_what_the_mirrored_point_would_pass() {
        let camera = camera(45.0);
        let mirrored = camera.reflected(WATER_Z);
        let side = |plane: &[f64; 4], [x, y, z]: [f64; 3]| {
            plane[0] * x + plane[1] * y + plane[2] * z + plane[3]
        };
        for (plane, flipped) in camera.frustum_planes.iter().zip(&mirrored.frustum_planes) {
            let above = side(flipped, [3.0, 4.0, 200.0]);
            let below = side(plane, [3.0, 4.0, 2.0 * WATER_Z as f64 - 200.0]);
            assert!((above - below).abs() < 1e-6 * below.abs().max(1.0));
        }
    }

    #[test]
    fn unproject_inverts_the_projection_on_the_water_plane() {
        let camera = camera(30.0);
        let plane = WaterPlane::new(&camera, WATER_Z);
        for point in [[60.0, -20.0], [0.0, 0.0], [-90.0, 45.0]] {
            let world = [point[0], point[1], WATER_Z as f64];
            let screen = project_vertex(world, &camera, SIZE[0], SIZE[1]).unwrap();
            let back = plane
                .unproject([screen[0] as f32, screen[1] as f32])
                .unwrap();
            // Screen coordinates are rounded to whole samples.
            assert!((back[0] - point[0]).abs() < 4.0, "{back:?} vs {point:?}");
            assert!((back[1] - point[1]).abs() < 4.0, "{back:?} vs {point:?}");
        }
    }

    #[test]
    fn ripple_shifts_one_step_and_darkens_both_extremes() {
        let base = 16 + 2 * 36 + 2 * 6 + 2;
        let shifted = |noise| {
            let mut c = cell(base);
            ripple_cell(&mut c, noise);
            c.fg as i32 - base as i32
        };
        assert_eq!(shifted(0.5), 0, "middle: unchanged");
        assert_eq!(shifted(0.7), 43, "lighter");
        assert_eq!(shifted(0.3), -43, "darker");
        assert_eq!(shifted(0.1), -43, "extreme dark wraps twice, back to dark");
        assert_eq!(shifted(0.9), -43, "extreme light wraps to dark");
    }

    #[test]
    fn ripple_leaves_cube_edges_and_greys_alone() {
        for fg in [0, 15, 240, 255] {
            assert!(!ripple_cell(&mut cell(fg), 0.7));
        }
        assert!(
            !ripple_cell(&mut cell(231), 0.7),
            "white cannot get lighter"
        );
        assert!(!ripple_cell(&mut cell(16), 0.3), "black cannot get darker");
    }

    #[test]
    fn rgb_cube_decomposition_bug_is_replicated() {
        // fg 150: red 3, green 4, blue 2. C++ computes blue as 26 - 3 * 6 = 8,
        // so the lighter shift skips the blue step it should have taken.
        let mut c = cell(150);
        assert!(ripple_cell(&mut c, 0.7));
        assert_eq!(c.fg, 150 + 42);
    }

    #[test]
    fn ripple_pass_covers_open_water_but_not_land() {
        let (grid_w, grid_h) = (240usize, 135usize);
        let camera = camera(45.0);
        let mut buf = SampleBuffer::new(grid_w as u32, grid_h as u32);
        // Left half is land above the water, right half is open (clear) water.
        let width = buf.width as usize;
        for (i, sample) in buf.samples.iter_mut().enumerate() {
            if i % width < width / 2 {
                sample.height = WATER_Z + 10.0;
            }
        }
        let run = |time| {
            let mut cells = vec![cell(16 + 2 * 36 + 2 * 6 + 2); grid_w * grid_h];
            let mut debug = vec![RenderDebugCell::default(); cells.len()];
            apply_water_ripple_pass(
                &buf.samples,
                &mut cells,
                grid_w as i32,
                &camera,
                WATER_Z,
                time,
                &mut debug,
            );
            cells
        };
        let cells = run(0.0);
        let changed = |cells: &[AnsiCell], columns: std::ops::Range<usize>| {
            (0..cells.len())
                .filter(|i| columns.contains(&(i % grid_w)))
                .filter(|&i| cells[i].fg != cell(16 + 2 * 36 + 2 * 6 + 2).fg)
                .count()
        };
        assert_eq!(
            changed(&cells, 0..grid_w / 2 - 2),
            0,
            "land must not ripple"
        );
        assert!(changed(&cells, grid_w / 2..grid_w) > 0, "water must ripple");
        let later = run(1.5);
        assert!(
            cells.iter().zip(&later).any(|(a, b)| a.fg != b.fg),
            "water must move"
        );
    }
}
