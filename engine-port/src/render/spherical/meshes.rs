//! Meshes on a sphere. Each is seen the way its middle is.

use std::f64::consts::PI;

use super::{SphereView, Way, arc, is_upside_down};
use crate::render::camera::GameCamera;
use crate::render::mesh_shader::{
    MeshInstance, ProjectedShape, Shape, compute_face_diffuse, transform,
};
use crate::render::parallel::{par_fill_cells, par_rows};
use crate::render::sample_buffer::Sample;
use crate::render::scene_pass::Scene;
use crate::world::instance::{Bbox, RuntimeInstance, mesh_bbox};

/// Nearby faces that are larger than this many screens are left out: a corner of theirs is
/// almost beside the camera.
const MAX_SCREENS: i32 = 2;
/// The rasterizer can not count farther than this, in samples.
const MAX_COORDINATE: i32 = 1 << 14;

/// The visible parts of a mesh, and which way they are seen.
type ProjectedMesh = Option<(Way, Vec<ProjectedShape>)>;

/// The meshes on the screen in drawing order.
pub(super) fn project(view: &SphereView, scene: &Scene, size: [i32; 2]) -> Vec<ProjectedMesh> {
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

    let mut projected: Vec<ProjectedMesh> = meshes.iter().map(|_| None).collect();
    par_fill_cells(&mut projected, 1, |_, i| {
        let (instance, bbox) = &meshes[i];
        project_mesh(view, scene.camera, *instance, bbox, size)
    });
    projected
}

/// Draw what is seen one way.
pub(super) fn draw(buf: &mut [Sample], size: [i32; 2], meshes: &[ProjectedMesh], way: Way) {
    let meshes = meshes.iter().flatten().filter(|mesh| mesh.0 == way);
    let shapes: Vec<_> = meshes.flat_map(|(_, shapes)| shapes).collect();
    par_rows(buf, size[0] as usize, 16, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / size[0];
        for shape in &shapes {
            shape.draw_rows(band, size[0], rows.clone(), f32::NEG_INFINITY, false);
        }
    });
}

fn project_mesh(
    view: &SphereView,
    camera: &GameCamera,
    (mesh, tm): MeshInstance,
    bbox: &Bbox,
    size: [i32; 2],
) -> ProjectedMesh {
    let middle = [0, 2, 4].map(|i| ((bbox[i] + bbox[i + 1]) * 0.5) as f32);
    let middle = view.see_position(middle)?;
    let is_mirrored = is_upside_down(middle.key);
    let [_, axis, _] = middle.vertex();
    let ends = [0, 2, 4].map(|i| [bbox[i] as f32, bbox[i + 1] as f32]);
    // The mirror image can be higher or lower on the screen.
    if view.is_outside(ends, if is_mirrored { 1 } else { 2 }) {
        return None;
    }

    let vertices: Vec<Option<[i32; 3]>> = mesh
        .vertices
        .iter()
        .map(|v| {
            let seen = view.see_position(transform(tm, [v.x, v.y, v.z, 1.0]))?;
            (seen.way == middle.way).then(|| seen.vertex())
        })
        .collect();
    let vertex = |i: u32| vertices.get(i as usize).copied().flatten();

    let mut shapes = Vec::new();
    for face in &mesh.faces {
        let [Some(a), Some(b), Some(c)] = face.indices.map(vertex) else {
            continue;
        };
        let mut corners = [a, b, c];
        if is_too_large(&corners, size) {
            continue;
        }
        let model = face.indices.map(|i| &mesh.vertices[i as usize]);
        let diffuse = compute_face_diffuse(model.map(|v| [v.x, v.y, v.z]), tm, camera);
        let mut colors = model.map(|v| [v.r, v.g, v.b]);
        if is_mirrored {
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
        shapes.extend(ProjectedShape::new(
            corners.map(|corner| with_flags(corner, size)),
            Shape::Face {
                colors,
                diffuse,
                double_sided: face.freestyle,
            },
        ));
    }
    for edge in &mesh.edges {
        if let (Some(a), Some(b)) = (vertex(edge.v0), vertex(edge.v1)) {
            let [a, b] = [a, b].map(|end| with_flags(end, size));
            shapes.extend(ProjectedShape::new([a, b, b], Shape::Edge));
        }
    }
    (!shapes.is_empty()).then_some((middle.way, shapes))
}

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
