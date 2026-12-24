//! Mesh pass: rasterizes AKM mesh instances into the SampleBuffer.
//!
//! Port of C++ `Renderer::RenderFace` and `RenderMesh` (render_world_pass.cpp).
//! Samples hold the interpolated vertex color as RGB555 and `MESH_FLAG`, which
//! sends them down the auto-material path of the resolve stage.

use std::ops::Range;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use crate::render::camera::GameCamera;
use crate::render::math::cull_flags;
use crate::render::parallel::{overlap, par_each, par_rows};
use crate::render::quantize::{pack_rgb555, rgb8_to_rgb5};
use crate::render::rasterizer::{RasterShader, bresenham_rows, is_drawn, rasterize_rows};
use crate::render::sample_buffer::{Sample, spare_bits};
use crate::render::scene_pass::Strips;

/// Shades one mesh face. Interpolates depth and the vertex color (0-255).
struct MeshShader {
    diffuse: u8,
    /// Water surface height, or -inf without water.
    water: f32,
    /// Whether this pass draws the world mirrored below the water.
    reflection: bool,
}

impl RasterShader<4> for MeshShader {
    #[inline(always)]
    fn blend(&self, sample: &mut Sample, &[z, r, g, b]: &[f32; 4]) {
        // Higher geometry is on top of lower geometry; at equal height the first wins.
        if sample.height >= z {
            return;
        }
        let shore = HEIGHT_SCALE as f32 / 8.0;
        let lines = spare_bits::GRID | spare_bits::WIREFRAME;
        if self.reflection {
            if z >= self.water + shore {
                return;
            }
            sample.height = z.min(self.water);
            sample.spare = (sample.spare & !lines) | spare_bits::MESH_FLAG | spare_bits::REFLECTION;
        } else {
            if z < self.water - shore {
                return;
            }
            sample.height = z.max(self.water);
            sample.spare =
                (sample.spare & !(spare_bits::PARITY_MASK | lines)) | spare_bits::MESH_FLAG | 1;
        }
        let channel = |v: f32| rgb8_to_rgb5((v as i32).clamp(0, 255) as u8);
        sample.visual = pack_rgb555(channel(r), channel(g), channel(b));
        sample.diffuse = self.diffuse;
    }
}

/// Transform `v` by a column-major 4x4 matrix, rounding the result to `f32` like
/// C++ `Product`.
#[inline(always)]
pub(super) fn transform(m: &[f64; 16], v: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = v.map(f64::from);
    std::array::from_fn(|i| (m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i] * w) as f32)
}

/// Brightness (0-255) of a face, from its model-space corners.
#[inline(always)]
pub(super) fn compute_face_diffuse(
    [a, b, c]: [[f32; 3]; 3],
    instance_tm: &[f64; 16],
    camera: &GameCamera,
) -> u8 {
    let e1: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let e2: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
    let normal = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
        0.0,
    ];
    let [nx, ny, nz] = transform(instance_tm, normal);
    let nz = nz / HEIGHT_SCALE as f32;
    let scale = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

    let [lx, ly, lz] = camera.light_dir;
    let ambient = camera.light_ambient;
    let df = scale * (nx * lx + ny * ly + nz * lz);
    let df = df * (1.0 - 0.5 * ambient) + 0.5 * ambient + 0.5;
    (df.clamp(0.0, 1.0) * 255.0) as u8
}

/// A mesh and its model-to-world matrix.
pub type MeshInstance<'a> = (&'a AkmMesh, &'a [f64; 16]);

/// How a mesh face or edge is drawn.
pub(super) enum Shape {
    Face {
        /// Vertex colors.
        colors: [[u8; 3]; 3],
        diffuse: u8,
        double_sided: bool,
    },
    /// A line from the first vertex to the second.
    Edge,
}

/// Part of a mesh in sample-buffer coordinates, ready to rasterize.
struct ProjectedShape {
    vertices: [[i32; 4]; 3],
    /// Screen rows the shape can touch.
    rows: Range<i32>,
    shape: Shape,
}

impl ProjectedShape {
    /// Edges mark samples of any height, so they count for all strips.
    #[inline(always)]
    fn touches(&self, strips: &Strips) -> bool {
        let [a, b, c] = self.vertices.map(|v| v[0]);
        matches!(self.shape, Shape::Edge) || strips.touch(&(a.min(b).min(c)..a.max(b).max(c)))
    }

    #[inline(always)]
    fn draw_rows(
        &self,
        buf: &mut [Sample],
        buf_w: i32,
        rows: Range<i32>,
        water: f32,
        reflection: bool,
    ) {
        if !overlap(&self.rows, &rows) {
            return;
        }
        match self.shape {
            Shape::Face {
                colors,
                diffuse,
                double_sided,
            } => {
                let mut order = [0, 1, 2];
                if reflection {
                    order.reverse(); // mirroring flips the winding
                }
                let vertices = order.map(|i| &self.vertices[i]);
                let varying = order.map(|i| {
                    let [r, g, b] = colors[i].map(f32::from);
                    [self.vertices[i][2] as f32, r, g, b]
                });
                let shader = MeshShader {
                    diffuse,
                    water,
                    reflection,
                };
                rasterize_rows(buf, buf_w, rows, &shader, vertices, &varying, double_sided);
            }
            Shape::Edge => {
                let [from, to] = [0, 1].map(|i: usize| {
                    let [x, y, z, _] = self.vertices[i];
                    [x, y, z]
                });
                bresenham_rows(buf, buf_w, rows, from, to, spare_bits::WIREFRAME);
            }
        }
    }
}

/// Projects the vertices of one mesh instance.
struct MeshProjection<'a> {
    camera: &'a GameCamera,
    instance_tm: &'a [f64; 16],
    /// Model space to samples, before perspective.
    view_instance_tm: [f64; 16],
    size: [i32; 2],
}

impl<'a> MeshProjection<'a> {
    fn new(camera: &'a GameCamera, instance_tm: &'a [f64; 16], size: [i32; 2]) -> Self {
        let hc = HEIGHT_CELLS as f64;
        let (mul, add) = (&camera.mul, &camera.add);
        let view = [
            [mul[0] * hc, mul[1] * hc, 0.0],
            [mul[2] * hc, mul[3] * hc, 0.0],
            [mul[4], mul[5], camera.view_tm[10]],
            *add,
        ];
        let mut view_instance_tm = [0.0; 16];
        for (column, tm) in view_instance_tm
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(instance_tm.as_chunks::<4>().0)
        {
            for (i, value) in column.iter_mut().take(3).enumerate() {
                *value = view[0][i] * tm[0]
                    + view[1][i] * tm[1]
                    + view[2][i] * tm[2]
                    + view[3][i] * tm[3];
            }
            column[3] = tm[3];
        }
        Self {
            camera,
            instance_tm,
            view_instance_tm,
            size,
        }
    }

    /// `None` if the vertex is behind a perspective camera.
    #[inline(always)]
    fn project(&self, [x, y, z]: [f32; 3]) -> Option<[i32; 4]> {
        let model = [x, y, z, 1.0];
        let [mut sx, mut sy, depth] = transform(&self.view_instance_tm, model);
        if self.camera.perspective {
            let [x, y, z] = transform(self.instance_tm, model);
            let hc = HEIGHT_CELLS as f32;
            let dist = self
                .camera
                .view_distance([(x * hc) as f64, (y * hc) as f64, z as f64]);
            if dist <= 0.0 {
                return None;
            }
            let scale = 1.0 / dist;
            let [ox, oy] = self.camera.view_ofs;
            sx = (sx - ox) * scale + ox;
            sy = (sy - oy) * scale + oy;
        }
        let [x, y, z] = [sx, sy, depth].map(|v| (v + 0.5).floor() as i32);
        Some([x, y, z, cull_flags(x, y, self.size[0], self.size[1])])
    }
}

/// Shapes that are drawn in order.
#[derive(Default)]
pub(super) struct ShapeList {
    shapes: Vec<ProjectedShape>,
    /// Screen rows the shapes can touch.
    rows: Range<i32>,
}

impl ShapeList {
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.rows = 0..0;
    }

    /// Add a shape, unless it is entirely off one side of the buffer.
    #[inline(always)]
    pub fn push(&mut self, vertices: [[i32; 4]; 3], shape: Shape) {
        let [a, b, c] = &vertices;
        if a[3] & b[3] & c[3] != 0 {
            return;
        }
        let rows = a[1].min(b[1]).min(c[1])..a[1].max(b[1]).max(c[1]) + 1;
        self.rows = if self.shapes.is_empty() {
            rows.clone()
        } else {
            self.rows.start.min(rows.start)..self.rows.end.max(rows.end)
        };
        self.shapes.push(ProjectedShape {
            vertices,
            rows,
            shape,
        });
    }

    /// Draw what lies in the screen rows `rows`; `buf` holds only those. Faces that touch none
    /// of `strips` are left out.
    #[inline(always)]
    pub fn draw_rows(
        &self,
        buf: &mut [Sample],
        buf_w: i32,
        rows: Range<i32>,
        water: f32,
        reflection: bool,
        strips: &Strips,
    ) {
        if !overlap(&self.rows, &rows) {
            return;
        }
        for shape in &self.shapes {
            if overlap(&shape.rows, &rows) && shape.touches(strips) {
                shape.draw_rows(buf, buf_w, rows.clone(), water, reflection);
            }
        }
    }
}

/// The faces and edges of a mesh instance that can be seen.
#[derive(Default)]
pub(super) struct ProjectedMesh {
    vertices: Vec<Option<[i32; 4]>>,
    pub shapes: ShapeList,
}

impl ProjectedMesh {
    /// Replace the content by the shapes of `mesh`, seen with `camera`.
    ///
    /// Faces with a vertex behind the camera are dropped.
    #[inline(always)]
    pub fn project(
        &mut self,
        (mesh, instance_tm): MeshInstance,
        camera: &GameCamera,
        size: [i32; 2],
        reflection: bool,
    ) {
        let projection = MeshProjection::new(camera, instance_tm, size);
        self.vertices.clear();
        let vertices = mesh.vertices.iter();
        let vertices = vertices.map(|v| projection.project([v.x, v.y, v.z]));
        self.vertices.extend(vertices);
        let vertex = |i: u32| self.vertices.get(i as usize).copied().flatten();

        self.shapes.clear();
        for face in &mesh.faces {
            let [Some(a), Some(b), Some(c)] = face.indices.map(vertex) else {
                continue;
            };
            let order = if reflection {
                [&c, &b, &a]
            } else {
                [&a, &b, &c]
            };
            if !is_drawn(order, face.freestyle) {
                continue;
            }
            let model = face.indices.map(|i| &mesh.vertices[i as usize]);
            self.shapes.push(
                [a, b, c],
                Shape::Face {
                    colors: model.map(|v| [v.r, v.g, v.b]),
                    diffuse: compute_face_diffuse(
                        model.map(|v| [v.x, v.y, v.z]),
                        instance_tm,
                        camera,
                    ),
                    double_sided: face.freestyle,
                },
            );
        }
        for edge in &mesh.edges {
            if let (Some(a), Some(b)) = (vertex(edge.v0), vertex(edge.v1)) {
                self.shapes.push([a, b, b], Shape::Edge);
            }
        }
    }
}

/// Rasterize mesh instances, in order, into the sample buffer.
///
/// Projection runs per mesh and rasterization per band of rows on the compute
/// task pool. Every band draws everything in order, so the output does not depend
/// on scheduling.
///
/// # Arguments
/// * `buf` - Flat sample buffer slice
/// * `size` - SAMPLE buffer width and height
/// * `instances` - Meshes with their instance transforms (model -> world)
/// * `camera` - Camera, mirrored by `GameCamera::reflected` for reflections
/// * `water_z` - Water surface height, if there is water
pub fn render_meshes(
    buf: &mut [Sample],
    size: [i32; 2],
    instances: &[MeshInstance],
    camera: &GameCamera,
    water_z: Option<f32>,
    reflection: bool,
) {
    let water = water_z.unwrap_or(f32::NEG_INFINITY);
    let mut projected: Vec<ProjectedMesh> = Vec::new();
    projected.resize_with(instances.len(), ProjectedMesh::default);
    let mut tasks: Vec<_> = instances.iter().zip(&mut projected).collect();
    par_each(&mut tasks, |(instance, mesh)| {
        mesh.project(**instance, camera, size, reflection);
    });
    let buf_w = size[0];
    let strips = Strips::all(buf_w);
    par_rows(buf, buf_w as usize, 16, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / buf_w;
        for mesh in &projected {
            mesh.shapes
                .draw_rows(band, buf_w, rows.clone(), water, reflection, &strips);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::akm_mesh::{AkmEdge, AkmFace, AkmVertex};

    const WATER: f32 = 55.0;
    const SIZE: [i32; 2] = [128, 128];
    const IDENTITY: [f64; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    fn blend(z: f32, reflection: bool) -> Sample {
        let mut sample = Sample::clear_state();
        let shader = MeshShader {
            diffuse: 180,
            water: WATER,
            reflection,
        };
        shader.blend(&mut sample, &[z, 255.0, 0.0, 0.0]);
        sample
    }

    /// A triangle lying on the ground, with a red, a green and a blue corner.
    fn triangle(indices: [u32; 3], freestyle: bool) -> AkmMesh {
        let corners = [
            ([0.0, 0.0], [255, 0, 0]),
            ([12.0, 0.0], [0, 255, 0]),
            ([0.0, 12.0], [0, 0, 255]),
        ];
        AkmMesh {
            vertices: corners
                .map(|([x, y], [r, g, b])| AkmVertex {
                    x,
                    y,
                    z: 100.0,
                    r,
                    g,
                    b,
                    alpha: 255,
                })
                .to_vec(),
            faces: vec![AkmFace { indices, freestyle }],
            edges: vec![],
        }
    }

    fn draw(mesh: &AkmMesh, perspective: bool, tm: &[f64; 16]) -> Vec<Sample> {
        let mut camera = GameCamera {
            pos: [5.0, 5.0, 100.0],
            yaw: 0.0,
            perspective,
            ..Default::default()
        };
        camera.update(SIZE[0] as f64, SIZE[1] as f64);
        let mut buf = vec![Sample::clear_state(); (SIZE[0] * SIZE[1]) as usize];
        render_meshes(&mut buf, SIZE, &[(mesh, tm)], &camera, None, false);
        buf
    }

    fn drawn(buf: &[Sample]) -> usize {
        buf.iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .count()
    }

    #[test]
    fn samples_hold_color_brightness_and_mesh_flag() {
        let sample = blend(100.0, false);
        assert_eq!(sample.visual, pack_rgb555(31, 0, 0));
        assert_eq!((sample.diffuse, sample.height), (180, 100.0));
        assert_eq!(sample.spare, spare_bits::MESH_FLAG | 1);
    }

    #[test]
    fn meshes_are_clipped_at_the_water_in_both_passes() {
        assert_eq!(blend(54.0, false).height, WATER);
        assert_eq!(blend(40.0, false).height, Sample::CLEAR_HEIGHT);
        let mirrored = blend(56.0, true);
        assert_eq!(mirrored.height, WATER);
        assert_eq!(
            mirrored.spare,
            spare_bits::MESH_FLAG | spare_bits::REFLECTION
        );
        assert_eq!(blend(60.0, true).height, Sample::CLEAR_HEIGHT);
    }

    #[test]
    fn higher_fragments_win() {
        let mut sample = blend(100.0, false);
        let shader = MeshShader {
            diffuse: 1,
            water: WATER,
            reflection: false,
        };
        shader.blend(&mut sample, &[100.0, 0.0, 0.0, 0.0]);
        assert_eq!(sample.diffuse, 180);
        shader.blend(&mut sample, &[101.0, 0.0, 0.0, 0.0]);
        assert_eq!(sample.diffuse, 1);
    }

    #[test]
    fn vertex_colors_are_interpolated() {
        let buf = draw(&triangle([0, 1, 2], false), false, &IDENTITY);
        let colors: std::collections::BTreeSet<u16> = buf
            .iter()
            .filter(|s| s.height != Sample::CLEAR_HEIGHT)
            .map(|s| s.visual)
            .collect();
        assert!(colors.len() > 50, "only {} colors", colors.len());
    }

    #[test]
    fn only_freestyle_faces_are_visible_from_behind() {
        for perspective in [false, true] {
            let count = |indices, freestyle| {
                drawn(&draw(&triangle(indices, freestyle), perspective, &IDENTITY))
            };
            assert!(count([0, 1, 2], false) > 100);
            assert_eq!(count([0, 2, 1], false), 0);
            assert!(count([0, 2, 1], true) > 100);
        }
    }

    #[test]
    fn the_instance_transform_moves_the_mesh() {
        let mut far = IDENTITY;
        far[12] = 1000.0;
        assert_eq!(drawn(&draw(&triangle([0, 1, 2], false), false, &far)), 0);
        let mut raised = IDENTITY;
        raised[14] = 20.0;
        let buf = draw(&triangle([0, 1, 2], false), false, &raised);
        let top = buf.iter().map(|s| s.height).fold(f32::MIN, f32::max);
        assert_eq!(top.round(), 120.0);
    }

    #[test]
    fn edges_only_set_the_wireframe_bit() {
        let mut mesh = triangle([0, 1, 2], false);
        mesh.faces.clear();
        mesh.edges.push(AkmEdge { v0: 0, v1: 1 });
        let buf = draw(&mesh, false, &IDENTITY);
        assert_eq!(drawn(&buf), 0);
        assert!(buf.iter().any(|s| s.spare & spare_bits::WIREFRAME != 0));
    }

    #[test]
    fn face_brightness_follows_the_light() {
        // Facing up, towards the light (+x) and away from it. Heights count 1/16.
        let camera = GameCamera::default();
        let up = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let to_light = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let from_light = [to_light[0], to_light[2], to_light[1]];
        // df * 0.75 + 0.25 + 0.5
        assert_eq!(compute_face_diffuse(up, &IDENTITY, &camera), 255);
        assert_eq!(compute_face_diffuse(to_light, &IDENTITY, &camera), 255);
        assert_eq!(
            compute_face_diffuse(from_light, &IDENTITY, &camera),
            (0.375 * 255.0) as u8
        );
    }
}
