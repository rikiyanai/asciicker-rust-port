//! Mesh shader: rasterizes mesh instance triangles into SampleBuffer.
//!
//! Ports the C++ `RenderFace` logic. MeshShader implements `RasterShader`
//! and writes RGB555 colors with `spare = MESH_FLAG` so that the resolve
//! stage takes the auto_mat path.

use std::ops::Range;

use crate::asset_loader::akm_mesh::{AkmMesh, AkmVertex};
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use crate::render::camera::GameCamera;
use crate::render::math::transform_vertex_perspective;
use crate::render::parallel::{par_fill_cells, par_rows};
use crate::render::quantize::{pack_rgb555, rgb8_to_rgb5};
use crate::render::rasterizer::{RasterShader, bresenham_rows, rasterize_rows};
use crate::render::sample_buffer::{Sample, spare_bits};

/// Mesh shader implementing `RasterShader` for mesh face triangles.
///
/// Writes packed RGB555 color into `sample.visual` and sets
/// `spare = MESH_FLAG`, directing the resolve stage to the auto_mat path.
pub struct MeshShader {
    /// Per-face color packed as RGB555.
    pub rgb555: u16,
    /// Lighting intensity.
    pub diffuse: u8,
    /// Water level used for normal/reflection mesh clamping.
    pub water_z: Option<f32>,
    /// Whether this pass is rendering reflected geometry.
    pub reflection_mode: bool,
}

impl RasterShader for MeshShader {
    fn blend(&self, sample: &mut Sample, z: f32, _bc: [f32; 3]) {
        // Depth test: LARGER z = closer/on top (Z-up world; higher objects occlude lower).
        // C++ render.cpp uses `if(sam.z < z)` — write if new fragment is higher.
        if !(sample.height < z || sample.height == Sample::CLEAR_HEIGHT) {
            return;
        }

        let mut write_z = z;
        let mut spare =
            (sample.spare & !(spare_bits::GRID | spare_bits::WIREFRAME)) | spare_bits::MESH_FLAG;

        if let Some(water_z) = self.water_z {
            let epsilon = HEIGHT_SCALE as f32 / 8.0;
            if self.reflection_mode {
                if z >= water_z + epsilon {
                    return;
                }
                if z > water_z {
                    write_z = water_z;
                }
                spare = (spare & !spare_bits::PARITY_MASK) | spare_bits::REFLECTION;
            } else {
                if z < water_z - epsilon {
                    return;
                }
                if z < water_z {
                    write_z = water_z;
                }
                spare = (spare & !spare_bits::PARITY_MASK) | 0x01;
            }
        } else {
            spare &= !spare_bits::PARITY_MASK;
        }

        sample.visual = self.rgb555;
        sample.diffuse = self.diffuse;
        sample.spare = spare;
        sample.height = write_z;
    }
}

/// Compute per-face diffuse lighting intensity (0-255).
///
/// Ports C++ render.cpp:1115-1146:
/// 1. Cross product of model-space edges → face normal
/// 2. Transform normal by instance matrix (rotation part)
/// 3. Divide z by HEIGHT_SCALE (world z is scaled)
/// 4. Normalize
/// 5. Lambertian n·l
/// 6. Ambient blend + 0.5 bias, clamp [0,1]
fn compute_face_diffuse(
    v0: [f64; 3],
    v1: [f64; 3],
    v2: [f64; 3],
    instance_tm: &[f64; 16],
    light_dir: [f32; 3],
    light_ambient: f32,
) -> u8 {
    // Edge vectors in model space
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];

    // Cross product → model-space normal
    let nx = e1[1] * e2[2] - e1[2] * e2[1];
    let ny = e1[2] * e2[0] - e1[0] * e2[2];
    let nz = e1[0] * e2[1] - e1[1] * e2[0];

    // Transform normal by instance matrix (3x3 rotation part, w=0)
    // C++ uses Product(r->inst_tm, n, inst_n) with n[3]=0
    let inx = instance_tm[0] * nx + instance_tm[4] * ny + instance_tm[8] * nz;
    let iny = instance_tm[1] * nx + instance_tm[5] * ny + instance_tm[9] * nz;
    let mut inz = instance_tm[2] * nx + instance_tm[6] * ny + instance_tm[10] * nz;

    // C++ render.cpp:1130 — scale z component by HEIGHT_SCALE
    inz /= HEIGHT_SCALE as f64;

    // Normalize
    let len = (inx * inx + iny * iny + inz * inz).sqrt();
    if len < 1e-12 {
        return 128; // degenerate normal → neutral lighting
    }
    let inv_len = 1.0 / len;

    // Lambertian n·l (C++ render.cpp:1134)
    let mut df = inv_len
        * (inx * light_dir[0] as f64 + iny * light_dir[1] as f64 + inz * light_dir[2] as f64);

    // Ambient blend (C++ render.cpp:1138)
    let amb = light_ambient as f64;
    df = df * (1.0 - 0.5 * amb) + 0.5 * amb;

    // Bias (C++ render.cpp:1139)
    df += 0.5;

    // Clamp [0, 1] (C++ render.cpp:1141-1144)
    df = df.clamp(0.0, 1.0);

    // Convert to u8 (C++ render.cpp:1146)
    (df * 255.0) as u8
}

/// Multiply a model-space point by an instance transform matrix (row-major).
///
/// Returns world-space `[f64; 3]`.
fn apply_instance_tm(model: [f64; 3], instance_tm: &[f64; 16]) -> [f64; 3] {
    let mx = model[0];
    let my = model[1];
    let mz = model[2];

    let wx = instance_tm[0] * mx + instance_tm[4] * my + instance_tm[8] * mz + instance_tm[12];
    let wy = instance_tm[1] * mx + instance_tm[5] * my + instance_tm[9] * mz + instance_tm[13];
    let wz = instance_tm[2] * mx + instance_tm[6] * my + instance_tm[10] * mz + instance_tm[14];

    [wx, wy, wz]
}

#[inline]
fn is_wireframe_face(face: &crate::asset_loader::akm_mesh::AkmFace) -> bool {
    face.freestyle || (face.visual & (1 << 31)) != 0 || (face.visual & (1 << 30)) != 0
}

/// A mesh and its model-to-world matrix.
pub type MeshInstance<'a> = (&'a AkmMesh, &'a [f64; 16]);

/// How one projected face is drawn.
enum FaceStyle {
    Solid(MeshShader),
    Wireframe,
}

/// A mesh face in sample-buffer coordinates, ready to rasterize.
struct ProjectedFace {
    vertices: [[i32; 4]; 3],
    /// Screen rows the face can touch.
    rows: Range<i32>,
    style: FaceStyle,
}

impl ProjectedFace {
    fn draw_rows(&self, buf: &mut [Sample], buf_w: i32, rows: Range<i32>) {
        if self.rows.start >= rows.end || rows.start >= self.rows.end {
            return;
        }
        let [a, b, c] = &self.vertices;
        match &self.style {
            // Double-sided for meshes
            FaceStyle::Solid(shader) => {
                rasterize_rows(buf, buf_w, rows, shader, [a, b, c], true);
            }
            FaceStyle::Wireframe => {
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    let xyz = |v: &[i32; 4]| [v[0], v[1], v[2]];
                    bresenham_rows(
                        buf,
                        buf_w,
                        rows.clone(),
                        xyz(from),
                        xyz(to),
                        spare_bits::WIREFRAME,
                    );
                }
            }
        }
    }
}

/// Transform a mesh from model space to world space to screen space.
///
/// Faces with a vertex behind the camera, or entirely off one side of the
/// buffer, are dropped.
fn project_mesh(
    (mesh, instance_tm): MeshInstance,
    camera: &GameCamera,
    [buf_w, buf_h]: [i32; 2],
    water_z: Option<f32>,
    reflection_mode: bool,
) -> Vec<ProjectedFace> {
    let model = |v: &AkmVertex| [v.x as f64, v.y as f64, v.z as f64];
    let vertices: Vec<Option<[i32; 4]>> = mesh
        .vertices
        .iter()
        .map(|vertex| {
            // Render space is HEIGHT_CELLS times world space horizontally, as in
            // C++ `BuildMeshViewTransformEuclidean` and `terrain_shader`.
            let [x, y, z] = apply_instance_tm(model(vertex), instance_tm);
            let scale = HEIGHT_CELLS as f64;
            transform_vertex_perspective([x * scale, y * scale, z], camera, buf_w, buf_h)
        })
        .collect();

    let mut faces = Vec::new();
    for face in &mesh.faces {
        let indices = face.indices.map(|i| i as usize);
        // Skips invalid indices too.
        let [Some(Some(a)), Some(Some(b)), Some(Some(c))] = indices.map(|i| vertices.get(i)) else {
            continue;
        };
        if a[3] & b[3] & c[3] != 0 {
            continue;
        }

        let style = if is_wireframe_face(face) {
            FaceStyle::Wireframe
        } else {
            // Average vertex colors for face color
            let [va, vb, vc] = indices.map(|i| &mesh.vertices[i]);
            let average = |a: u8, b: u8, c: u8| ((a as u16 + b as u16 + c as u16) / 3) as u8;
            FaceStyle::Solid(MeshShader {
                rgb555: pack_rgb555(
                    rgb8_to_rgb5(average(va.r, vb.r, vc.r)),
                    rgb8_to_rgb5(average(va.g, vb.g, vc.g)),
                    rgb8_to_rgb5(average(va.b, vb.b, vc.b)),
                ),
                // Face normal lighting (C++ render.cpp:1115-1146).
                diffuse: compute_face_diffuse(
                    model(va),
                    model(vb),
                    model(vc),
                    instance_tm,
                    camera.light_dir,
                    camera.light_ambient,
                ),
                water_z,
                reflection_mode,
            })
        };
        faces.push(ProjectedFace {
            vertices: [*a, *b, *c],
            rows: a[1].min(b[1]).min(c[1])..a[1].max(b[1]).max(c[1]) + 1,
            style,
        });
    }
    faces
}

/// Rasterize mesh instances, in order, into the sample buffer.
///
/// Projection runs per mesh and rasterization per band of rows on the compute
/// task pool. Every band draws all faces in order, so the output does not depend
/// on scheduling.
///
/// # Arguments
/// * `buf` - Flat sample buffer slice
/// * `size` - SAMPLE buffer width and height
/// * `instances` - Meshes with their instance transforms (model -> world)
/// * `camera` - Camera with view matrix and perspective parameters
pub fn render_meshes(
    buf: &mut [Sample],
    size: [i32; 2],
    instances: &[MeshInstance],
    camera: &GameCamera,
    water_z: Option<f32>,
    reflection_mode: bool,
) {
    const BAND_ROWS: usize = 16;

    let mut projected: Vec<Vec<ProjectedFace>> = instances.iter().map(|_| Vec::new()).collect();
    par_fill_cells(&mut projected, 1, |_, i| {
        project_mesh(instances[i], camera, size, water_z, reflection_mode)
    });
    if projected.iter().all(Vec::is_empty) {
        return;
    }
    let buf_w = size[0];
    par_rows(buf, buf_w as usize, BAND_ROWS, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / buf_w;
        for face in projected.iter().flatten() {
            face.draw_rows(band, buf_w, rows.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::sample_buffer::spare_bits;

    #[test]
    fn test_mesh_shader_writes_rgb555() {
        let mut sample = Sample::clear_state();
        let shader = MeshShader {
            rgb555: 0x1234,
            diffuse: 200,
            water_z: None,
            reflection_mode: false,
        };
        shader.blend(&mut sample, 100.0, [0.33, 0.33, 0.34]);

        assert_eq!(sample.visual, 0x1234, "Should write RGB555 color");
        assert_eq!(sample.diffuse, 200, "Should write diffuse");
        assert_eq!(
            sample.spare & spare_bits::MESH_FLAG,
            spare_bits::MESH_FLAG,
            "Mesh must have MESH_FLAG set"
        );
        assert_eq!(sample.height, 100.0, "Should write depth");
    }

    #[test]
    fn test_mesh_shader_depth_test() {
        // Write an initial fragment (via CLEAR_HEIGHT path)
        let mut sample = Sample::clear_state();
        let shader_low = MeshShader {
            rgb555: 0x1111,
            diffuse: 200,
            water_z: None,
            reflection_mode: false,
        };
        shader_low.blend(&mut sample, 50.0, [0.33, 0.33, 0.34]);
        assert_eq!(sample.visual, 0x1111);

        // Write a HIGHER z fragment -- SHOULD overwrite (higher = on top in Z-up)
        let shader_high = MeshShader {
            rgb555: 0x2222,
            diffuse: 100,
            water_z: None,
            reflection_mode: false,
        };
        shader_high.blend(&mut sample, 200.0, [0.33, 0.33, 0.34]);
        assert_eq!(
            sample.visual, 0x2222,
            "Higher z fragment should overwrite lower (on top in Z-up)"
        );

        // Write a LOWER z fragment -- should NOT overwrite
        let shader_below = MeshShader {
            rgb555: 0x3333,
            diffuse: 255,
            water_z: None,
            reflection_mode: false,
        };
        shader_below.blend(&mut sample, 25.0, [0.33, 0.33, 0.34]);
        assert_eq!(
            sample.visual, 0x2222,
            "Lower z fragment should not overwrite higher (underneath in Z-up)"
        );
    }

    #[test]
    fn test_mesh_shader_clamps_normal_mesh_to_water_plane_and_sets_normal_parity() {
        let mut sample = Sample::clear_state();
        let shader = MeshShader {
            rgb555: 0x4321,
            diffuse: 180,
            water_z: Some(55.0),
            reflection_mode: false,
        };

        shader.blend(&mut sample, 54.0, [0.33, 0.33, 0.34]);

        assert_eq!(sample.height, 55.0, "Normal mesh should clamp up to water");
        assert_eq!(
            sample.spare & spare_bits::PARITY_MASK,
            0x01,
            "Normal mesh should set normal parity bit"
        );
        assert_ne!(
            sample.spare & spare_bits::MESH_FLAG,
            0,
            "Normal mesh should keep MESH_FLAG"
        );
    }

    #[test]
    fn test_mesh_shader_clamps_reflection_mesh_to_water_plane_and_sets_reflection_parity() {
        let mut sample = Sample::clear_state();
        let shader = MeshShader {
            rgb555: 0x2468,
            diffuse: 180,
            water_z: Some(55.0),
            reflection_mode: true,
        };

        shader.blend(&mut sample, 56.0, [0.33, 0.33, 0.34]);

        assert_eq!(
            sample.height, 55.0,
            "Reflected mesh should clamp down to water"
        );
        assert_eq!(
            sample.spare & spare_bits::PARITY_MASK,
            spare_bits::REFLECTION,
            "Reflected mesh should set reflection parity bits"
        );
        assert_ne!(
            sample.spare & spare_bits::MESH_FLAG,
            0,
            "Reflected mesh should keep MESH_FLAG"
        );
    }

    #[test]
    fn test_mesh_shader_rejects_geometry_far_below_water_in_normal_pass() {
        let mut sample = Sample::clear_state();
        let shader = MeshShader {
            rgb555: 0x7777,
            diffuse: 180,
            water_z: Some(55.0),
            reflection_mode: false,
        };

        shader.blend(&mut sample, 40.0, [0.33, 0.33, 0.34]);

        assert_eq!(
            sample.height,
            Sample::CLEAR_HEIGHT,
            "Normal mesh below water gate should not render"
        );
    }

    #[test]
    fn test_render_mesh_writes_wireframe_bits_for_freestyle_faces() {
        use crate::asset_loader::akm_mesh::{AkmFace, AkmMesh, AkmVertex};

        let mesh = AkmMesh {
            vertices: vec![
                AkmVertex {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    r: 255,
                    g: 255,
                    b: 255,
                    alpha: 255,
                },
                AkmVertex {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                    r: 255,
                    g: 255,
                    b: 255,
                    alpha: 255,
                },
                AkmVertex {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                    r: 255,
                    g: 255,
                    b: 255,
                    alpha: 255,
                },
            ],
            faces: vec![AkmFace {
                indices: [0, 1, 2],
                visual: 0,
                freestyle: true,
            }],
            edges: vec![],
        };

        let mut camera = GameCamera::default();
        let buf_w = 128;
        let buf_h = 128;
        camera.pos = [0.0, -20.0, 0.0];
        camera.update(buf_w as f64, buf_h as f64);

        let instance_tm: [f64; 16] = [
            10.0, 0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 5.0, 5.0, 0.0, 1.0,
        ];
        let mut buf = vec![Sample::clear_state(); (buf_w * buf_h) as usize];

        render_meshes(
            &mut buf,
            [buf_w, buf_h],
            &[(&mesh, &instance_tm)],
            &camera,
            None,
            false,
        );

        let wireframe_samples = buf
            .iter()
            .filter(|s| (s.spare & spare_bits::WIREFRAME) != 0)
            .count();
        let filled_mesh_samples = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT && (s.spare & spare_bits::MESH_FLAG) != 0)
            .count();

        assert!(
            wireframe_samples > 0,
            "Freestyle face should emit wireframe bits"
        );
        assert_eq!(
            filled_mesh_samples, 0,
            "Freestyle face should skip filled triangle rasterization"
        );
    }
}
