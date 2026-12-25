//! The terrain of a sphere. Triangles that are large on the screen are divided until they are
//! small, because straight lines on the map are not straight there.

use std::f64::consts::PI;
use std::ops::Range;

use super::{Bounds, Seen, SphereView, Vec4, Way, arc, dot4, from_fn};
use crate::asset_loader::constants::{HEIGHT_CELLS, VISUAL_CELLS};
use crate::render::camera::GameCamera;
use crate::render::parallel::{overlap, par_each};
use crate::render::rasterizer::{is_drawn, rasterize_rows};
use crate::render::sample_buffer::Sample;
use crate::render::scene_pass::{Scene, Strips};
use crate::render::simd::vectorized;
use crate::render::terrain_shader::{
    TerrainShader, VISUAL_PER_HEIGHT, draw_grid_cross, triangle_corners, triangle_diffuse,
};
use crate::terrain::patch_runtime::RuntimePatch;

/// Triangles that are not larger than this are drawn, in samples.
const SMALL: f32 = 96.0;
/// How often a triangle is divided at most.
const MAX_DIVISIONS: usize = 3;
/// Triangles near the opposite side of the world that are larger than this part of the screen
/// are smeared across all of it, so they are left out.
const MAX_SMEAR: f32 = 1.25;

const SIDE: usize = HEIGHT_CELLS + 1;

/// Patches that a thread projects at once.
pub(super) const PATCHES: usize = 64;

struct Vertex<'a> {
    /// Without what C++ rounds, if it is between others. See [`exact`](Self::exact).
    point: Vec4,
    seen: Option<Seen>,
    /// Beyond the point opposite to the anchor, where the map covers the sphere again.
    is_beyond: bool,
    /// Place in the material map of the patch.
    uv: [f32; 2],
    /// Those that it is between.
    ends: Option<[&'a Self; 2]>,
}

fn middle(a: Vec4, b: Vec4) -> Vec4 {
    let sum: Vec4 = from_fn(|i| a[i] + b[i]);
    let inverse = 1.0 / dot4(sum, sum).sqrt();
    sum.map(|v| v * inverse)
}

impl<'a> Vertex<'a> {
    fn between(view: &SphereView, a: &'a Self, b: &'a Self) -> Self {
        let point = middle(a.point, b.point);
        let mut vertex = Self {
            point,
            seen: view.see(point),
            is_beyond: false,
            uv: [0, 1].map(|i| 0.5 * (a.uv[i] + b.uv[i])),
            ends: Some([a, b]),
        };
        // Finding out what C++ rounds takes long, and it seldom makes a difference.
        let seen = vertex.seen.as_ref();
        if !seen.is_some_and(|seen| view.is_certain(point, seen)) {
            vertex.point = vertex.exact(view);
            vertex.seen = view.see(vertex.point);
            vertex.ends = None;
        }
        vertex
    }

    /// The point as C++ has it.
    fn exact(&self, view: &SphereView) -> Vec4 {
        match self.ends {
            Some([a, b]) => view.as_on_map(middle(a.exact(view), b.exact(view))),
            None => self.point,
        }
    }
}

struct Triangle {
    vertices: [[i32; 4]; 3],
    varying: [[f32; 3]; 3],
    diffuse: u8,
}

/// Where the corners of the height cells of a patch are.
struct Corners {
    /// The patch, to find out whether it changed.
    place: [i32; 2],
    height: [[u16; SIDE]; SIDE],
    points: [Vec4; SIDE * SIDE],
    /// Which ones are beyond the point opposite to the anchor, as bits.
    beyond: u32,
}

impl Default for Corners {
    fn default() -> Self {
        Self {
            place: [i32::MIN; 2],
            height: [[0; SIDE]; SIDE],
            points: [[0.0; 4]; SIDE * SIDE],
            beyond: 0,
        }
    }
}

impl Corners {
    /// Keep the corners if the patch is the same as before, because finding out where they are
    /// takes long.
    #[inline(always)]
    fn update(&mut self, view: &SphereView, patch: &RuntimePatch) {
        let place = [patch.x, patch.y];
        if self.place == place && self.height == patch.height {
            return;
        }
        self.place = place;
        self.height = patch.height;
        self.beyond = 0;
        for (i, point) in self.points.iter_mut().enumerate() {
            let [y, x] = [i / SIDE, i % SIDE];
            let at = |patch: i32, i: usize| {
                (patch * VISUAL_CELLS as i32 + (i * VISUAL_PER_HEIGHT) as i32) as f32
            };
            let pos = [at(patch.x, x), at(patch.y, y), patch.height[y][x] as f32];
            *point = view.embed(pos);
            self.beyond |= u32::from(!view.is_on_sphere(pos[0], pos[1])) << i;
        }
    }
}

/// What is seen one way of some patches, in drawing order.
#[derive(Default)]
struct Layer {
    triangles: Vec<Triangle>,
    patches: Vec<ProjectedPatch>,
}

/// The part of a patch that is seen one way.
struct ProjectedPatch {
    /// Index in the chunk.
    patch: usize,
    triangles: Range<usize>,
    /// The corners of the height cells, if all are seen this way.
    grid: Option<[[[i32; 4]; SIDE]; SIDE]>,
    columns: Range<i32>,
    rows: Range<i32>,
}

/// Some patches of the map, seen or not.
#[derive(Default)]
pub(super) struct PatchChunk {
    bounds: Vec<Bounds>,
    corners: Vec<Corners>,
    /// By way.
    layers: [Layer; 2],
}

/// Project the patches of the map into `chunks`, in drawing order. Returns the patches.
pub(super) fn project<'a>(
    view: &SphereView,
    scene: &Scene<'a>,
    size: [i32; 2],
    chunks: &mut Vec<PatchChunk>,
) -> Vec<&'a RuntimePatch> {
    let mut patches = Vec::new();
    let terrain = scene.terrain;
    terrain.query_visible(&[], |patch| patches.push(patch));
    chunks.resize_with(patches.len().div_ceil(PATCHES), PatchChunk::default);
    let mut tasks: Vec<_> = chunks.iter_mut().zip(patches.chunks(PATCHES)).collect();
    par_each(&mut tasks, |(chunk, patches)| {
        project_chunk(view, scene.camera, patches, size, chunk);
    });
    patches
}

vectorized! {
    fn project_chunk(
        view: &SphereView,
        camera: &GameCamera,
        patches: &[&RuntimePatch],
        size: [i32; 2],
        chunk: &mut PatchChunk,
    ) {
        chunk.bounds.resize_with(patches.len(), Bounds::default);
        chunk.corners.resize_with(patches.len(), Corners::default);
        for layer in &mut chunk.layers {
            layer.triangles.clear();
            layer.patches.clear();
        }
        let places = chunk.bounds.iter_mut().zip(&mut chunk.corners);
        for (i, (patch, (bounds, corners))) in patches.iter().zip(places).enumerate() {
            let along = |patch: i32| [patch, patch + 1].map(|p| (p * VISUAL_CELLS as i32) as f32);
            let heights = [patch.lo, patch.hi].map(f32::from);
            bounds.update(view, [along(patch.x), along(patch.y), heights]);
            if view.is_outside(bounds, 2) {
                continue;
            }
            corners.update(view, patch);
            project_patch(view, camera, (i, patch), corners, size, &mut chunk.layers);
        }
    }
}

#[inline(always)]
fn project_patch(
    view: &SphereView,
    camera: &GameCamera,
    (index, patch): (usize, &RuntimePatch),
    corners: &Corners,
    size: [i32; 2],
    layers: &mut [Layer; 2],
) {
    let is_beyond = |i: usize| corners.beyond >> i & 1 != 0;
    let mut seen = [None; SIDE * SIDE];
    view.see_block(&corners.points, &mut seen);
    let vertices: [Vertex; SIDE * SIDE] = std::array::from_fn(|i| Vertex {
        point: corners.points[i],
        seen: seen[i].filter(|_| !is_beyond(i)),
        is_beyond: is_beyond(i),
        uv: [i % SIDE, i / SIDE].map(|i| (i * VISUAL_PER_HEIGHT) as f32),
        ends: None,
    });
    // Only a patch that is seen one way has its picture between those of its corners.
    let way = vertices[0].seen.map(|seen| seen.way);
    let way = way.filter(|&way| {
        let mut all = vertices.iter();
        all.all(|v| v.seen.is_some_and(|seen| seen.way == way))
    });
    if way.is_some() && is_off_screen(vertices.iter().flat_map(|v| &v.seen), size) {
        return;
    }

    let first = [0, 1].map(|way: usize| layers[way].triangles.len());
    for i in 0..2 * HEIGHT_CELLS * HEIGHT_CELLS {
        let corners = triangle_corners(patch.diag, i).map(|[y, x]| &vertices[y * SIDE + x]);
        let mut projection = TriangleProjection {
            view,
            size,
            diffuse: || triangle_diffuse(patch, i, camera),
            layers,
        };
        projection.add(corners, 0);
    }
    for (i, layer) in layers.iter_mut().enumerate() {
        let triangles = first[i]..layer.triangles.len();
        let grid = way.filter(|&way| way as usize == i).map(|_| {
            let vertex = |i: usize| {
                let [x, y, key] = vertices[i].seen.map_or([0; 3], |seen| seen.vertex());
                [x, y, key, 0]
            };
            std::array::from_fn(|y| std::array::from_fn(|x| vertex(y * SIDE + x)))
        });
        let drawn = layer.triangles[triangles.clone()].iter();
        let drawn = drawn.flat_map(|triangle| &triangle.vertices);
        let drawn = drawn.chain(grid.iter().flat_map(|grid| grid.as_flattened()));
        let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
        for vertex in drawn {
            for axis in 0..2 {
                low[axis] = low[axis].min(vertex[axis]);
                high[axis] = high[axis].max(vertex[axis]);
            }
        }
        if low[0] > high[0] {
            continue;
        }
        // A grid line can be drawn just past the last vertex.
        let [columns, rows] = [0, 1].map(|axis| low[axis]..high[axis].saturating_add(2));
        layer.patches.push(ProjectedPatch {
            patch: index,
            triangles,
            grid,
            columns,
            rows,
        });
    }
}

/// Projects the parts of one triangle of a patch.
struct TriangleProjection<'a, D: Fn() -> u8> {
    view: &'a SphereView,
    size: [i32; 2],
    diffuse: D,
    layers: &'a mut [Layer; 2],
}

impl<D: Fn() -> u8> TriangleProjection<'_, D> {
    /// Add a triangle or the parts of it that are small enough.
    fn add(&mut self, vertices: [&Vertex; 3], divisions: usize) {
        if vertices.iter().all(|vertex| vertex.is_beyond) {
            return;
        }
        let size = self.size;
        if let [Some(a), Some(b), Some(c)] = vertices.map(|vertex| vertex.seen)
            && a.way == b.way
            && a.way == c.way
        {
            let seen = [a, b, c];
            let extent = [0, 1].map(|axis| {
                let [a, b, c] = seen.map(|s| s.at[axis]);
                a.max(b).max(c) - a.min(b).min(c)
            });
            if is_off_screen(seen.iter(), size) {
                return;
            }
            if extent.iter().all(|&extent| extent <= SMALL) {
                let corners = seen.map(|s| s.vertex());
                let corners = corners.map(|[x, y, key]| [x, y, key, 0]);
                if is_drawn(corners.each_ref(), false) {
                    let triangle = Triangle {
                        vertices: corners,
                        varying: std::array::from_fn(|i| {
                            let [u, v] = vertices[i].uv;
                            [corners[i][2] as f32, u, v]
                        }),
                        diffuse: (self.diffuse)(),
                    };
                    self.layers[a.way as usize].triangles.push(triangle);
                }
                return;
            }
            let is_far = seen.iter().all(|s| arc(s.key) >= 0.5 * PI);
            if is_far && (0..2).any(|i| extent[i] > size[i] as f32 * MAX_SMEAR) {
                return;
            }
        }
        if divisions == MAX_DIVISIONS {
            return;
        }
        let [a, b, c] = vertices;
        let middles = [(a, b), (b, c), (c, a)].map(|(p, q)| Vertex::between(self.view, p, q));
        let [ab, bc, ca] = &middles;
        for part in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            self.add(part, divisions + 1);
        }
    }
}

impl PatchChunk {
    /// Draw what is seen one way in the screen rows `rows`; `buf` holds only those. `patches`
    /// are those of the chunk. Patches that touch none of `strips` are left out.
    #[inline(always)]
    pub fn draw_rows(
        &self,
        patches: &[&RuntimePatch],
        buf: &mut [Sample],
        width: i32,
        rows: Range<i32>,
        way: Way,
        strips: &Strips,
    ) {
        let layer = &self.layers[way as usize];
        for projected in &layer.patches {
            if !overlap(&projected.rows, &rows) || !strips.touch(&projected.columns) {
                continue;
            }
            for triangle in &layer.triangles[projected.triangles.clone()] {
                let shader = TerrainShader {
                    patch: patches[projected.patch],
                    diffuse: triangle.diffuse,
                    water: f32::NEG_INFINITY,
                    reflection: false,
                };
                let vertices = triangle.vertices.each_ref();
                let varying = &triangle.varying;
                rasterize_rows(buf, width, rows.clone(), &shader, vertices, varying, false);
            }
            if let Some(grid) = &projected.grid {
                draw_grid_cross(buf, width, rows.clone(), grid);
            }
        }
    }
}

/// Whether points are all on the same side of the screen.
#[inline(always)]
fn is_off_screen<'a>(seen: impl Iterator<Item = &'a Seen> + Clone, size: [i32; 2]) -> bool {
    (0..2).any(|axis| {
        seen.clone().all(|s| s.at[axis] < 0.0)
            || seen.clone().all(|s| s.at[axis] >= size[axis] as f32)
    })
}

#[cfg(test)]
mod tests {
    use asciicker_sim::movement::spherical::Sphere;

    use super::super::Planet;
    use super::*;

    #[test]
    fn points_between_others_are_seen_where_cpp_sees_them() {
        let sphere = Sphere::new(1.0 / 3600.0, [5.0, -5.0, 55.0]).unwrap();
        let planet = Planet {
            sphere,
            pose: sphere.pose_at(40.0, 20.0),
            first_person: false,
            pitch: 0.0,
        };
        let view = SphereView::new(&planet, 55.0, 30.0, [484.0, 274.0], [0, 0]);
        let corner = |x: f32, y: f32, z: f32| {
            let point = view.embed([x, y, z]);
            Vertex {
                point,
                seen: view.see(point),
                is_beyond: false,
                uv: [0.0; 2],
                ends: None,
            }
        };
        let (mut count, mut certain) = (0, 0);
        for i in 0..100_000 {
            let [x, y] = [i * 37 % 91 - 45, i * 53 % 89 - 44].map(|v| v as f32 * 2.0);
            let z = (i * 7919 % 4000) as f32;
            let [a, b, c] = [
                corner(x, y, z),
                corner(x + 2.0, y, z + (i % 300) as f32),
                corner(x, y + 2.0, z + (i % 170) as f32),
            ];
            let [ab, bc] = [(&a, &b), (&b, &c)].map(|(a, b)| Vertex::between(&view, a, b));
            let inner = Vertex::between(&view, &ab, &bc);
            let last = Vertex::between(&view, &inner, &ab);
            // As C++ does it, one after the other.
            let exact = |a: Vec4, b: Vec4| view.as_on_map(middle(a, b));
            let [exact_ab, exact_bc] = [exact(a.point, b.point), exact(b.point, c.point)];
            let exact_inner = exact(exact_ab, exact_bc);
            let exact_last = exact(exact_inner, exact_ab);
            let all = [exact_ab, exact_bc, exact_inner, exact_last];
            for (vertex, exact) in [&ab, &bc, &inner, &last].into_iter().zip(all) {
                let place = |seen: Option<Seen>| seen.map(|seen| (seen.way, seen.vertex()));
                assert_eq!(place(vertex.seen), place(view.see(exact)), "{x} {y} {z}");
                count += 1;
                certain += usize::from(vertex.ends.is_some());
            }
        }
        assert!(certain * 10 > count * 7, "only {certain} of {count}");
    }
}
