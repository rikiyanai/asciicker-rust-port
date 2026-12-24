//! The Perlin noise that moves the water.
//!
//! Port of C++ render.cpp:3860-3903. The reflections are drawn by `scene_pass`.

use crate::render::camera::GameCamera;
use crate::render::debug_cells::{RenderDebugCell, debug_flags};
use crate::render::math::mat4_mul_vec4;
use crate::render::perlin::{LANES, OctaveNoise};
use crate::render::sample_buffer::{SampleBuffer, spare_bits};
use crate::render::types::AnsiCell;

/// How fast the noise evolves. C++ advances it by 0.02 per 16666 microseconds.
const NOISE_PER_SECOND: f64 = 0.02 / 0.016666;

/// Animates the water surface with Perlin noise color shifts.
///
/// Port of the C++ water pass in render_resolve.cpp. Applies to every cell whose
/// four samples all lie below the water: reflections as well as open water. The
/// noise is sampled where the cell meets the water plane, so waves stay put when
/// the camera moves.
pub struct Ripples {
    surface: WaterPlane,
    water_z: f32,
    noise: OctaveNoise,
}

impl Ripples {
    /// The water at `water_z` after `time` seconds, seen with `camera`.
    pub fn new(camera: &GameCamera, water_z: f32, time: f32) -> Self {
        Self {
            surface: WaterPlane::new(camera, water_z),
            water_z,
            noise: OctaveNoise::new(time as f64 * NOISE_PER_SECOND),
        }
    }

    /// Move the water in `cells`, which begin at `first_row` and were resolved from `samples`.
    #[inline(always)]
    pub fn apply(
        &self,
        samples: &SampleBuffer,
        first_row: usize,
        cells: &mut [AnsiCell],
        mut debug: Option<&mut [RenderDebugCell]>,
    ) {
        let stride = samples.width as usize;
        let width = (stride - 4) / 2;
        for (block, cells) in cells.chunks_mut(LANES).enumerate() {
            let first = block * LANES;
            // Where the cells meet the water plane.
            let (mut x, mut y) = ([0.0; LANES], [0.0; LANES]);
            let mut is_moving = [false; LANES];
            for (i, cell) in cells.iter_mut().enumerate() {
                let (cx, cy) = ((first + i) % width, first_row + (first + i) / width);
                // Skip the 2-sample border
                let corner = (2 + 2 * cy) * stride + 2 + 2 * cx;
                let quadrants = [corner, corner + 1, corner + stride, corner + stride + 1];
                let quadrants = quadrants.map(|i| samples.samples[i]);
                if !quadrants.iter().all(|sample| sample.height < self.water_z)
                    || quadrants
                        .iter()
                        .any(|sample| sample.spare & spare_bits::WIREFRAME != 0)
                {
                    continue;
                }
                let screen = [2 * cx, 2 * cy].map(|v| v as f32);
                let Some(point) = self.surface.unproject(screen) else {
                    cell.gl = b' '; // beyond the horizon
                    continue;
                };
                [x[i], y[i]] = point.map(|v| v * 0.05);
                is_moving[i] = true;
            }
            if is_moving == [false; LANES] {
                continue;
            }
            let noise = self.noise.at(x, y);
            for (i, cell) in cells.iter_mut().enumerate() {
                if is_moving[i]
                    && ripple_cell(cell, noise[i])
                    && let Some(debug) = &mut debug
                {
                    debug[first + i].flags |= debug_flags::APPLIED_RIPPLE;
                }
            }
        }
    }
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
    #[inline(always)]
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
            Ripples::new(&camera, WATER_Z, time).apply(&buf, 0, &mut cells, None);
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
