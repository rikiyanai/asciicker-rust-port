//! Vertex projection shared by the terrain pass and the water ripples.

use super::camera::GameCamera;

/// Project a render-space point (world x and y times `HEIGHT_CELLS`, raw height)
/// into sample-buffer coordinates.
///
/// Port of the per-vertex code of C++ `RenderPatch`, for both camera modes.
/// Depth is world height, mirrored by `GameCamera::reflected`.
///
/// Returns `[x, y, z, cull_flags]`, or `None` if the point is behind a
/// perspective camera. `cull_flags`: bit 0 = left of the buffer, 1 = right,
/// 2 = below, 3 = above.
#[inline(always)]
pub fn project_vertex(
    world: [f64; 3],
    camera: &GameCamera,
    buf_w: i32,
    buf_h: i32,
) -> Option<[i32; 4]> {
    let [wx, wy, wz] = world;
    let fx = camera.mul[0] * wx + camera.mul[2] * wy;
    let fy = camera.mul[1] * wx + camera.mul[3] * wy + camera.mul[5] * wz;

    let [ix, iy] = if camera.perspective {
        // view_dir is divided by the focal length, so the camera target is at 1.
        let dist = camera.view_distance(world);
        if dist <= 0.0 {
            return None;
        }
        let scale = 1.0 / dist;
        let axis = |f: f64, axis: usize| {
            let ofs = camera.view_ofs[axis] as f64;
            let origin = ((camera.add[axis] - ofs) * scale as f64 + ofs) as f32;
            (f as f32 * scale + origin + 0.5).floor() as i32
        };
        [axis(fx, 0), axis(fy, 1)]
    } else if camera.snap_to_cells {
        [
            (fx + 0.5 + camera.add[0]).floor() as i32,
            (fy + 0.5 + camera.add[1]).floor() as i32,
        ]
    } else {
        // The camera offset is truncated so that every vertex moves alike.
        [
            (fx + 0.5).floor() as i32 + camera.add[0] as i32,
            (fy + 0.5).floor() as i32 + camera.add[1] as i32,
        ]
    };
    let iz = (camera.view_tm[10] * wz + camera.view_tm[14].trunc()).floor() as i32;
    Some([ix, iy, iz, cull_flags(ix, iy, buf_w, buf_h)])
}

/// Which sides of the buffer a point lies beyond.
pub fn cull_flags(x: i32, y: i32, buf_w: i32, buf_h: i32) -> i32 {
    (x < 0) as i32 | ((x > buf_w) as i32) << 1 | ((y < 0) as i32) << 2 | ((y > buf_h) as i32) << 3
}

/// Column-major matrix times column vector.
pub fn mat4_mul_vec4(m: &[f64; 16], v: [f64; 4]) -> [f64; 4] {
    [
        m[0] * v[0] + m[4] * v[1] + m[8] * v[2] + m[12] * v[3],
        m[1] * v[0] + m[5] * v[1] + m[9] * v[2] + m[13] * v[3],
        m[2] * v[0] + m[6] * v[1] + m[10] * v[2] + m[14] * v[3],
        m[3] * v[0] + m[7] * v[1] + m[11] * v[2] + m[15] * v[3],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [i32; 2] = [484, 274];

    fn camera(perspective: bool, yaw: f32) -> GameCamera {
        let mut camera = GameCamera {
            pos: [12.0, -7.0, 90.0],
            perspective,
            yaw,
            ..Default::default()
        };
        camera.update(SIZE[0] as f64, SIZE[1] as f64);
        camera
    }

    fn project(camera: &GameCamera, [x, y, z]: [f64; 3]) -> [i32; 4] {
        project_vertex([x * 4.0, y * 4.0, z], camera, SIZE[0], SIZE[1]).unwrap()
    }

    #[test]
    fn camera_target_projects_to_the_buffer_center() {
        for perspective in [false, true] {
            for yaw in [0.0, 45.0, 200.0] {
                let [x, y, z, cull] = project(&camera(perspective, yaw), [12.0, -7.0, 90.0]);
                // Snapping to whole cells moves the image by up to two samples.
                assert!((x - SIZE[0] / 2).abs() <= 2, "x {x}");
                assert!((y - SIZE[1] / 2).abs() <= 2, "y {y}");
                assert_eq!((z, cull), (90, 0));
            }
        }
    }

    #[test]
    fn only_perspective_shrinks_distant_geometry() {
        // At yaw 0 the camera looks along +y.
        let width = |camera: &GameCamera, y: f64| {
            project(camera, [22.0, y, 90.0])[0] - project(camera, [2.0, y, 90.0])[0]
        };
        let flat = camera(false, 0.0);
        assert_eq!(width(&flat, -7.0), width(&flat, 60.0));
        let deep = camera(true, 0.0);
        assert!(width(&deep, -7.0) > width(&deep, 60.0));
    }

    #[test]
    fn points_behind_a_perspective_camera_are_dropped() {
        let behind = [12.0 * 4.0, -4000.0, 90.0];
        assert!(project_vertex(behind, &camera(true, 0.0), SIZE[0], SIZE[1]).is_none());
        assert!(project_vertex(behind, &camera(false, 0.0), SIZE[0], SIZE[1]).is_some());
    }

    #[test]
    fn cull_flags_name_the_side() {
        let cases = [
            (-1, 5, 1),
            (485, 5, 2),
            (5, -1, 4),
            (5, 275, 8),
            (5, 5, 0),
            (-1, -1, 5),
        ];
        for (x, y, expected) in cases {
            assert_eq!(cull_flags(x, y, SIZE[0], SIZE[1]), expected);
        }
    }
}
