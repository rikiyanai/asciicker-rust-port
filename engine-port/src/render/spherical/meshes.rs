//! Meshes on a sphere. Each is seen the way its middle is.

use std::f64::consts::PI;

use super::{BLOCK, Bounds, SphereView, Vec4, Way, arc, is_upside_down};
use crate::render::camera::GameCamera;
use crate::render::mesh_shader::{MeshInstance, Shape, ShapeList, compute_face_diffuse, transform};
use crate::render::parallel::par_each;
use crate::render::rasterizer::is_drawn;
use crate::render::scene_pass::Scene;
use crate::render::simd::vectorized;
use crate::world::instance::{Bbox, RuntimeInstance, mesh_bbox};

/// Nearby faces that are larger than this many screens are left out: a corner of theirs is
/// almost beside the camera.
const MAX_SCREENS: i32 = 2;
/// The rasterizer can not count farther than this, in samples.
const MAX_COORDINATE: i32 = 1 << 14;

/// Where a position on the map is.
struct Embedded {
    pos: [f32; 3],
    /// Not beyond the point opposite to the anchor.
    is_on_sphere: bool,
}

/// The visible parts of a mesh.
#[derive(Default)]
pub(super) struct ProjectedMesh {
    /// Which way they are seen, if there are any.
    pub way: Option<Way>,
    pub shapes: ShapeList,
    bounds: Bounds,
    /// The vertices, and the points where they are.
    embedded: Vec<Embedded>,
    points: Vec<Vec4>,
    vertices: Vec<Option<[i32; 3]>>,
}

/// Project the meshes of the map into `projected`, in drawing order. Returns how many there are.
pub(super) fn project(
    view: &SphereView,
    scene: &Scene,
    size: [i32; 2],
    projected: &mut Vec<ProjectedMesh>,
) -> usize {
    let mut meshes: Vec<(MeshInstance, Bbox)> = Vec::new();
    for instance in scene.world.query_visible(&[]) {
        if let RuntimeInstance::Mesh {
            mesh_id, tm, bbox, ..
        } = instance
            && let Some(mesh) = scene.mesh_registry.loaded.get(mesh_id)
        {
            meshes.push(((mesh, tm), *bbox));
        }
    }
    let placed = scene.placed.iter();
    meshes.extend(placed.map(|&(mesh, tm)| ((mesh, tm), mesh_bbox(mesh, tm))));

    if projected.len() < meshes.len() {
        projected.resize_with(meshes.len(), ProjectedMesh::default);
    }
    let mut tasks: Vec<_> = meshes.iter().zip(projected).collect();
    par_each(&mut tasks, |((instance, bbox), projected)| {
        project_mesh(view, scene.camera, *instance, bbox, size, projected);
    });
    meshes.len()
}

vectorized! {
    fn project_mesh(
        view: &SphereView,
        camera: &GameCamera,
        instance: MeshInstance<'_>,
        bbox: &Bbox,
        size: [i32; 2],
        projected: &mut ProjectedMesh,
    ) {
        projected.way = None;
        projected.shapes.clear();
        projected.bounds.update(view, [0, 2, 4].map(|i| [bbox[i] as f32, bbox[i + 1] as f32]));
        // Off to the side it does not matter where the middle is.
        if view.is_outside(&projected.bounds, 1) {
            return;
        }
        let middle = [0, 2, 4].map(|i| ((bbox[i] + bbox[i + 1]) * 0.5) as f32);
        let Some(middle) = view.see_position(middle) else {
            return;
        };
        let is_mirrored = is_upside_down(middle.key);
        let [_, axis, _] = middle.vertex();
        // The mirror image can be higher or lower on the screen.
        if !is_mirrored && view.is_outside(&projected.bounds, 2) {
            return;
        }
        projected.way = Some(middle.way);
        projected.see_vertices(view, instance, middle.way);
        projected.add_shapes(camera, instance, is_mirrored.then_some(axis), size);
    }
}

impl ProjectedMesh {
    #[inline(always)]
    fn see_vertices(&mut self, view: &SphereView, (mesh, tm): MeshInstance, way: Way) {
        let count = mesh.vertices.len();
        self.embedded.resize_with(count, || Embedded {
            pos: [f32::NAN; 3],
            is_on_sphere: false,
        });
        self.points.resize(count, [0.0; 4]);
        let places = self.embedded.iter_mut().zip(&mut self.points);
        for (v, (embedded, point)) in mesh.vertices.iter().zip(places) {
            let pos = transform(tm, [v.x, v.y, v.z, 1.0]);
            // Most meshes stay where they are, and finding out where that is takes long.
            if embedded.pos != pos {
                *embedded = Embedded {
                    pos,
                    is_on_sphere: view.is_on_sphere(pos[0], pos[1]),
                };
                *point = view.embed(pos);
            }
        }

        self.vertices.clear();
        let blocks = self.points.chunks(BLOCK).zip(self.embedded.chunks(BLOCK));
        for (points, embedded) in blocks {
            let mut seen = [None; BLOCK];
            view.see_block(points, &mut seen);
            let vertices = seen.iter().zip(embedded).map(|(seen, embedded)| {
                let seen = seen.filter(|seen| embedded.is_on_sphere && seen.way == way)?;
                Some(seen.vertex())
            });
            self.vertices.extend(vertices);
        }
    }

    /// `mirror` is the row of the screen that the mesh is turned around, if it is upside down.
    #[inline(always)]
    fn add_shapes(
        &mut self,
        camera: &GameCamera,
        (mesh, tm): MeshInstance,
        mirror: Option<i32>,
        size: [i32; 2],
    ) {
        let vertex = |i: u32| self.vertices.get(i as usize).copied().flatten();
        for face in &mesh.faces {
            let [Some(a), Some(b), Some(c)] = face.indices.map(vertex) else {
                continue;
            };
            let mut corners = [a, b, c];
            if is_too_large(&corners, size) {
                continue;
            }
            let model = face.indices.map(|i| &mesh.vertices[i as usize]);
            let mut colors = model.map(|v| [v.r, v.g, v.b]);
            if let Some(axis) = mirror {
                for [_, y, _] in &mut corners {
                    *y = 2 * axis - *y;
                }
                // Mirroring flips the winding.
                corners.swap(1, 2);
                colors.swap(1, 2);
            }
            if corners
                .iter()
                .any(|[x, y, _]| x.abs().max(y.abs()) >= MAX_COORDINATE)
            {
                continue;
            }
            let corners = corners.map(|corner| with_flags(corner, size));
            if !is_drawn(corners.each_ref(), face.freestyle) {
                continue;
            }
            let diffuse = compute_face_diffuse(model.map(|v| [v.x, v.y, v.z]), tm, camera);
            self.shapes.push(
                corners,
                Shape::Face {
                    colors,
                    diffuse,
                    double_sided: face.freestyle,
                },
            );
        }
        for edge in &mesh.edges {
            if let (Some(a), Some(b)) = (vertex(edge.v0), vertex(edge.v1)) {
                let [a, b] = [a, b].map(|end| with_flags(end, size));
                self.shapes.push([a, b, b], Shape::Edge);
            }
        }
    }
}

#[inline(always)]
fn with_flags([x, y, key]: [i32; 3], size: [i32; 2]) -> [i32; 4] {
    [
        x,
        y,
        key,
        crate::render::math::cull_flags(x, y, size[0], size[1]),
    ]
}

/// Whether a face is stretched because a corner is almost beside the camera. On the other half
/// of the world faces are really that large.
fn is_too_large(corners: &[[i32; 3]; 3], size: [i32; 2]) -> bool {
    let range = |axis: usize| {
        let [a, b, c] = corners.map(|corner| corner[axis]);
        (a.min(b).min(c), a.max(b).max(c))
    };
    let (_, nearest) = range(2);
    let is_near = arc(nearest as f32) < 0.5 * PI;
    is_near
        && (0..2).any(|axis| {
            let (min, max) = range(axis);
            max - min > MAX_SCREENS * size[axis]
        })
}
