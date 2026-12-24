//! Mesh pass: rasterizes AKM mesh instances into the SampleBuffer.
//!
//! Port of C++ `Renderer::RenderFace` and `RenderMesh` (render_world_pass.cpp).
//! Samples hold the interpolated vertex color as RGB555 and `MESH_FLAG`, which
//! sends them down the auto-material path of the resolve stage.

use std::ops::Range;

use crate::asset_loader::akm_mesh::{AkmFace, AkmMesh, AkmVertex, FACES_PER_GROUP, FaceGroup};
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
    /// For each side of the buffer a function `[x, y, z, 1]` of model space that is negative
    /// for what is beside it (or behind the camera).
    sides: [[f64; 4]; 4],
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
            sides: sides(camera, instance_tm, &view_instance_tm, size),
        }
    }

    /// Whether all vertices of a group are off the same side of the buffer, or behind the camera.
    /// Nothing of such a group is drawn.
    #[inline(always)]
    fn is_beside(&self, group: &FaceGroup) -> bool {
        // More than the rounding errors of the vertices.
        const SLACK: f64 = -0.02;
        self.sides.iter().any(|side| {
            let most = |axis: usize| {
                let [min, max] = group.bounds[axis].map(f64::from);
                (side[axis] * min).max(side[axis] * max)
            };
            most(0) + most(1) + most(2) + side[3] < SLACK
        })
    }

    /// A range with all vertices of what can be seen.
    fn needed_vertices(&self, mesh: &AkmMesh) -> Range<usize> {
        if !mesh.edges.is_empty() {
            return 0..mesh.vertices.len();
        }
        let groups = mesh.groups.iter().filter(|group| !self.is_beside(group));
        let ranges = groups.map(|group| group.vertices.clone());
        let all = ranges.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end));
        all.filter(|all| !all.is_empty()).unwrap_or(0..0)
    }

    /// Whether something that can be seen may use one of `vertices`.
    fn needs_any(&self, mesh: &AkmMesh, vertices: &Range<usize>) -> bool {
        let uses = |group: &FaceGroup| {
            group.vertices.start < vertices.end && vertices.start < group.vertices.end
        };
        let mut groups = mesh.groups.iter();
        !mesh.edges.is_empty() || groups.any(|group| uses(group) && !self.is_beside(group))
    }

    /// Put the vertices on the screen, those behind a perspective camera as `None`.
    #[inline(always)]
    fn place(&self, vertices: &[AkmVertex], corners: &mut [Corner]) {
        // Loops over plain arrays use the vector instructions.
        const BLOCK: usize = 32;
        let hc = HEIGHT_CELLS as f32;
        let [ox, oy] = self.camera.view_ofs;
        for (vertices, corners) in vertices.chunks(BLOCK).zip(corners.chunks_mut(BLOCK)) {
            let (mut x, mut y, mut z) = ([0.0; BLOCK], [0.0; BLOCK], [0.0; BLOCK]);
            for (i, vertex) in vertices.iter().enumerate() {
                (x[i], y[i], z[i]) = (vertex.x, vertex.y, vertex.z);
            }
            let mut at = [[0; BLOCK]; 4];
            let mut distances = [1.0; BLOCK];
            for (i, ((&x, &y), &z)) in x.iter().zip(&y).zip(&z).enumerate() {
                let model = [x, y, z, 1.0];
                let [mut sx, mut sy, depth] = transform(&self.view_instance_tm, model);
                if self.camera.perspective {
                    let [x, y, z] = transform(self.instance_tm, model);
                    let render = [(x * hc) as f64, (y * hc) as f64, z as f64];
                    distances[i] = self.camera.view_distance(render);
                    let scale = 1.0 / distances[i];
                    sx = (sx - ox) * scale + ox;
                    sy = (sy - oy) * scale + oy;
                }
                let [x, y, z] = [sx, sy, depth].map(|v| (v + 0.5).floor() as i32);
                (at[0][i], at[1][i], at[2][i]) = (x, y, z);
                at[3][i] = cull_flags(x, y, self.size[0], self.size[1]);
            }
            for (i, corner) in corners.iter_mut().enumerate() {
                let is_behind = distances[i] <= 0.0;
                *corner = (!is_behind).then(|| [at[0][i], at[1][i], at[2][i], at[3][i]]);
            }
        }
    }

    /// Add the faces of a group that can be seen. Those with a vertex behind the camera are
    /// dropped.
    #[inline(always)]
    fn add_faces(
        &self,
        mesh: &AkmMesh,
        faces: &[AkmFace],
        corners: &[Corner],
        reflection: bool,
        shapes: &mut ShapeList,
    ) {
        for face in faces {
            let [Some(a), Some(b), Some(c)] = face.indices.map(|i| corner(corners, i)) else {
                continue;
            };
            let order = if reflection {
                [&c, &b, &a]
            } else {
                [&a, &b, &c]
            };
            if a[3] & b[3] & c[3] != 0 || !is_drawn(order, face.freestyle) {
                continue;
            }
            let model = face.indices.map(|i| &mesh.vertices[i as usize]);
            let diffuse = compute_face_diffuse(
                model.map(|v| [v.x, v.y, v.z]),
                self.instance_tm,
                self.camera,
            );
            shapes.push(
                [a, b, c],
                Shape::Face {
                    colors: model.map(|v| [v.r, v.g, v.b]),
                    diffuse,
                    double_sided: face.freestyle,
                },
            );
        }
    }
}

/// See `MeshProjection::sides`. They are two samples away from the buffer.
fn sides(
    camera: &GameCamera,
    instance_tm: &[f64; 16],
    view_instance_tm: &[f64; 16],
    size: [i32; 2],
) -> [[f64; 4]; 4] {
    const MARGIN: f64 = 2.0;
    let row = |tm: &[f64; 16], i: usize| [tm[i], tm[4 + i], tm[8 + i], tm[12 + i]];
    let mut distance = [0.0, 0.0, 0.0, 1.0];
    if camera.perspective {
        distance[3] = 0.0;
        for (axis, scale) in [HEIGHT_CELLS as f64, HEIGHT_CELLS as f64, 1.0]
            .into_iter()
            .enumerate()
        {
            let (dir, pos) = (camera.view_dir[axis] as f64, camera.view_pos[axis] as f64);
            for (sum, value) in distance.iter_mut().zip(row(instance_tm, axis)) {
                *sum += value * scale * dir;
            }
            distance[3] -= pos * dir;
        }
    }
    let side = |axis: usize, sign: f64, at: f64| {
        let origin = camera.view_ofs[axis] as f64;
        let mut side = row(view_instance_tm, axis);
        side[3] -= origin;
        std::array::from_fn(|i| sign * (side[i] - (at - origin) * distance[i]))
    };
    let [width, height] = size.map(f64::from);
    [
        side(0, 1.0, -MARGIN),
        side(0, -1.0, width + MARGIN),
        side(1, 1.0, -MARGIN),
        side(1, -1.0, height + MARGIN),
    ]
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

/// A vertex on the screen, unless it is behind the camera.
type Corner = Option<[i32; 4]>;

#[inline(always)]
fn corner(corners: &[Corner], index: u32) -> Corner {
    corners.get(index as usize).copied().flatten()
}

/// Vertices or faces that a thread projects at once.
const PART: usize = 64 * FACES_PER_GROUP;

/// The faces and edges of a mesh instance that can be seen.
#[derive(Default)]
pub(super) struct ProjectedMesh {
    corners: Vec<Corner>,
    /// Those of `PART` faces each. The edges are in the last one.
    parts: Vec<ShapeList>,
}

impl ProjectedMesh {
    /// Replace the content by the shapes of a mesh. [`last_tasks`](Self::last_tasks) follow
    /// when these are done.
    pub fn first_tasks<'v, 'a>(
        &'v mut self,
        instance: MeshInstance<'a>,
        tasks: &mut Vec<MeshTask<'v, 'a>>,
    ) {
        let (mesh, _) = instance;
        self.corners.resize(mesh.vertices.len(), None);
        let parts = mesh.faces.len().div_ceil(PART).max(1);
        self.parts.resize_with(parts, ShapeList::default);
        if is_large(mesh) {
            for (i, corners) in self.corners.chunks_mut(PART).enumerate() {
                tasks.push(MeshTask::Vertices(instance, i * PART, corners));
            }
        } else {
            tasks.push(MeshTask::Whole(instance, self));
        }
    }

    pub fn last_tasks<'v, 'a>(
        &'v mut self,
        instance: MeshInstance<'a>,
        tasks: &mut Vec<MeshTask<'v, 'a>>,
    ) {
        if is_large(instance.0) {
            for (i, shapes) in self.parts.iter_mut().enumerate() {
                tasks.push(MeshTask::Part(instance, i, &self.corners, shapes));
            }
        }
    }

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
        for shapes in &self.parts {
            shapes.draw_rows(buf, buf_w, rows.clone(), water, reflection, strips);
        }
    }
}

/// Whether several threads share the mesh.
fn is_large(mesh: &AkmMesh) -> bool {
    mesh.vertices.len().max(mesh.faces.len()) > PART
}

/// A piece of the work to project a mesh.
pub(super) enum MeshTask<'v, 'a> {
    Whole(MeshInstance<'a>, &'v mut ProjectedMesh),
    /// The vertices from this one on.
    Vertices(MeshInstance<'a>, usize, &'v mut [Corner]),
    /// One of `ProjectedMesh::parts`.
    Part(MeshInstance<'a>, usize, &'v [Corner], &'v mut ShapeList),
}

impl MeshTask<'_, '_> {
    #[inline(always)]
    pub fn run(&mut self, camera: &GameCamera, size: [i32; 2], reflection: bool) {
        match self {
            Self::Whole((mesh, tm), projected) => {
                let projection = MeshProjection::new(camera, tm, size);
                let ProjectedMesh { corners, parts } = &mut **projected;
                let needed = projection.needed_vertices(mesh);
                projection.place(&mesh.vertices[needed.clone()], &mut corners[needed]);
                add_part(&projection, mesh, 0, corners, reflection, &mut parts[0]);
            }
            Self::Vertices((mesh, tm), first, corners) => {
                let projection = MeshProjection::new(camera, tm, size);
                let vertices = *first..*first + corners.len();
                if projection.needs_any(mesh, &vertices) {
                    projection.place(&mesh.vertices[vertices], corners);
                }
            }
            Self::Part((mesh, tm), part, corners, shapes) => {
                let projection = MeshProjection::new(camera, tm, size);
                add_part(&projection, mesh, *part, corners, reflection, shapes);
            }
        }
    }
}

#[inline(always)]
fn add_part(
    projection: &MeshProjection,
    mesh: &AkmMesh,
    part: usize,
    corners: &[Corner],
    reflection: bool,
    shapes: &mut ShapeList,
) {
    let start = part * PART;
    let faces = &mesh.faces[start.min(mesh.faces.len())..];
    let is_last = faces.len() <= PART;
    let faces = &faces[..faces.len().min(PART)];
    let groups = mesh.groups.iter().skip(start / FACES_PER_GROUP);
    shapes.clear();
    for (faces, group) in faces.chunks(FACES_PER_GROUP).zip(groups) {
        if !projection.is_beside(group) {
            projection.add_faces(mesh, faces, corners, reflection, shapes);
        }
    }
    if is_last {
        for edge in &mesh.edges {
            if let (Some(a), Some(b)) = (corner(corners, edge.v0), corner(corners, edge.v1)) {
                shapes.push([a, b, b], Shape::Edge);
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
    let rounds = [ProjectedMesh::first_tasks, ProjectedMesh::last_tasks];
    for add_tasks in rounds {
        let mut tasks = Vec::new();
        for (&instance, mesh) in instances.iter().zip(&mut projected) {
            add_tasks(mesh, instance, &mut tasks);
        }
        par_each(&mut tasks, |task| task.run(camera, size, reflection));
    }
    let buf_w = size[0];
    let strips = Strips::all(buf_w);
    par_rows(buf, buf_w as usize, 16, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / buf_w;
        for mesh in &projected {
            mesh.draw_rows(band, buf_w, rows.clone(), water, reflection, &strips);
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
        AkmMesh::new(
            corners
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
            vec![AkmFace { indices, freestyle }],
            vec![],
        )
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

    /// Groups beside the screen are left out, but nothing that would be drawn.
    #[test]
    fn groups_beside_the_screen_do_not_matter() {
        // A bent surface that is much larger than the view.
        let side = 90;
        let vertices = (0..side * side).map(|i| {
            let [x, y] = [i % side, i / side].map(|v| (v - side / 2) as f32);
            AkmVertex {
                x,
                y,
                z: 100.0 + 60.0 * (x * 0.3).sin() * (y * 0.2).cos(),
                r: (i % 256) as u8,
                g: (x.abs() * 5.0) as u8,
                b: (y.abs() * 5.0) as u8,
                alpha: 255,
            }
        });
        let faces = (0..(side - 1) * (side - 1)).flat_map(|i| {
            let at = (i / (side - 1) * side + i % (side - 1)) as u32;
            let right = at + 1;
            let above = at + side as u32;
            [[at, right, above], [right, above + 1, above]].map(|indices| AkmFace {
                indices,
                freestyle: at.is_multiple_of(3),
            })
        });
        let mesh = AkmMesh::new(vertices.collect(), faces.collect(), vec![]);
        assert!(is_large(&mesh));
        let mut everywhere = mesh.clone();
        for group in &mut everywhere.groups {
            group.bounds = [[-1e6, 1e6]; 3];
        }

        let mut left_out = 0;
        for view in 0..40 {
            let turn = view as f32 * 0.7;
            let mut camera = GameCamera {
                pos: [30.0 * turn.sin(), 30.0 * turn.cos(), 100.0],
                yaw: view as f32 * 37.0,
                zoom: 1.0 + (view % 4) as f32,
                perspective: view % 2 == 0,
                ..Default::default()
            };
            camera.update(SIZE[0] as f64, SIZE[1] as f64);
            let projection = MeshProjection::new(&camera, &IDENTITY, SIZE);
            left_out += mesh
                .groups
                .iter()
                .filter(|g| projection.is_beside(g))
                .count();
            let [some, all] = [&mesh, &everywhere].map(|mesh| {
                let mut buf = vec![Sample::clear_state(); (SIZE[0] * SIZE[1]) as usize];
                render_meshes(&mut buf, SIZE, &[(mesh, &IDENTITY)], &camera, None, false);
                buf
            });
            assert!(drawn(&all) > 0, "view {view}");
            let [some, all] = [&some, &all].map(|buf| bytemuck::cast_slice::<_, u8>(buf));
            assert!(some == all, "view {view}");
        }
        assert!(left_out > 40 * mesh.groups.len() / 4, "only {left_out}");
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
