//! The terrain of a sphere. Triangles that are large on the screen are divided until they are
//! small, because straight lines on the map are not straight there.

use std::f64::consts::PI;
use std::ops::Range;

use super::{Seen, SphereView, Vec4, Way, arc, dot4, from_fn};
use crate::asset_loader::constants::{HEIGHT_CELLS, VISUAL_CELLS};
use crate::render::camera::GameCamera;
use crate::render::parallel::{par_fill_cells, par_rows};
use crate::render::rasterizer::rasterize_rows;
use crate::render::sample_buffer::Sample;
use crate::render::terrain_shader::{
    TerrainShader, VISUAL_PER_HEIGHT, draw_grid_cross, triangle_corners, triangle_diffuse,
};
use crate::terrain::RuntimeTerrain;
use crate::terrain::patch_runtime::RuntimePatch;

/// Triangles that are not larger than this are drawn, in samples.
const SMALL: f32 = 96.0;
/// How often a triangle is divided at most.
const MAX_DIVISIONS: usize = 3;
/// Triangles near the opposite side of the world that are larger than this part of the screen
/// are smeared across all of it, so they are left out.
const MAX_SMEAR: f32 = 1.25;

const SIDE: usize = HEIGHT_CELLS + 1;

#[derive(Clone, Copy)]
struct Vertex {
    point: Vec4,
    seen: Option<Seen>,
    /// Beyond the point opposite to the anchor, where the map covers the sphere again.
    is_beyond: bool,
    /// Place in the material map of the patch.
    uv: [f32; 2],
}

impl Vertex {
    fn between(view: &SphereView, a: &Self, b: &Self) -> Self {
        let sum: Vec4 = from_fn(|i| a.point[i] + b.point[i]);
        let inverse = 1.0 / dot4(sum, sum).sqrt();
        let point = sum.map(|v| v * inverse);
        Self {
            point,
            seen: view.see(point),
            is_beyond: false,
            uv: [0, 1].map(|i| 0.5 * (a.uv[i] + b.uv[i])),
        }
    }
}

struct Triangle {
    way: Way,
    vertices: [[i32; 4]; 3],
    varying: [[f32; 3]; 3],
    diffuse: u8,
}

/// A patch that is on the screen.
pub(super) struct ProjectedPatch<'a> {
    patch: &'a RuntimePatch,
    triangles: Vec<Triangle>,
    /// The corners of the height cells, if all are seen the same way.
    grid: Option<(Way, [[[i32; 4]; SIDE]; SIDE])>,
    rows: Range<i32>,
}

/// The patches on the screen in drawing order.
pub(super) fn project<'a>(
    view: &SphereView,
    camera: &GameCamera,
    terrain: &'a RuntimeTerrain,
    size: [i32; 2],
) -> Vec<ProjectedPatch<'a>> {
    const PATCHES_PER_ROW: usize = 8;

    let mut patches = Vec::new();
    terrain.query_visible(&[], |patch| patches.push(patch));
    let mut projected: Vec<Option<ProjectedPatch>> = patches.iter().map(|_| None).collect();
    par_fill_cells(&mut projected, PATCHES_PER_ROW, |x, y| {
        ProjectedPatch::new(view, camera, patches[y * PATCHES_PER_ROW + x], size)
    });
    projected.into_iter().flatten().collect()
}

/// Draw what is seen one way.
pub(super) fn draw(buf: &mut [Sample], size: [i32; 2], patches: &[ProjectedPatch], way: Way) {
    const BAND_ROWS: usize = 16;

    let width = size[0];
    par_rows(buf, width as usize, BAND_ROWS, |first_row, band| {
        let first_row = first_row as i32;
        let rows = first_row..first_row + band.len() as i32 / width;
        for patch in patches {
            patch.draw_rows(band, width, rows.clone(), way);
        }
    });
}

impl<'a> ProjectedPatch<'a> {
    fn new(
        view: &SphereView,
        camera: &GameCamera,
        patch: &'a RuntimePatch,
        size: [i32; 2],
    ) -> Option<Self> {
        let along = |patch: i32| [patch, patch + 1].map(|p| (p * VISUAL_CELLS as i32) as f32);
        let heights = [patch.lo, patch.hi].map(f32::from);
        if view.is_outside([along(patch.x), along(patch.y), heights], 2) {
            return None;
        }
        let corners: [[Vertex; SIDE]; SIDE] = std::array::from_fn(|y| {
            std::array::from_fn(|x| {
                let at = |patch: i32, i: usize| {
                    (patch * VISUAL_CELLS as i32 + (i * VISUAL_PER_HEIGHT) as i32) as f32
                };
                let pos = [at(patch.x, x), at(patch.y, y), patch.height[y][x] as f32];
                let point = view.embed(pos);
                let is_beyond = !view.is_on_sphere(pos[0], pos[1]);
                Vertex {
                    point,
                    seen: if is_beyond { None } else { view.see(point) },
                    is_beyond,
                    uv: [x, y].map(|i| (i * VISUAL_PER_HEIGHT) as f32),
                }
            })
        });
        let all = corners.as_flattened();
        if all.iter().all(|corner| corner.is_beyond) {
            return None;
        }
        let seen: Option<Vec<Seen>> = all.iter().map(|corner| corner.seen).collect();
        // Only a patch that is seen one way has its picture between those of its corners.
        let seen = seen.filter(|seen| seen.iter().all(|s| s.way == seen[0].way));
        if seen.as_ref().is_some_and(|seen| is_off_screen(seen, size)) {
            return None;
        }

        let mut projected = Self {
            patch,
            triangles: Vec::new(),
            grid: seen.map(|seen| {
                let vertex = |y: usize, x: usize| {
                    let [x, y, key] = seen[y * SIDE + x].vertex();
                    [x, y, key, 0]
                };
                let row = |y| std::array::from_fn(|x| vertex(y, x));
                (seen[0].way, std::array::from_fn(row))
            }),
            rows: 0..0,
        };
        for i in 0..2 * HEIGHT_CELLS * HEIGHT_CELLS {
            let vertices = triangle_corners(patch.diag, i).map(|[y, x]| corners[y][x]);
            let diffuse = triangle_diffuse(patch, i, camera);
            projected.add(view, vertices, diffuse, size, 0);
        }

        let vertices = projected.triangles.iter().flat_map(|t| &t.vertices);
        let grid = projected
            .grid
            .iter()
            .flat_map(|(_, grid)| grid.as_flattened());
        let rows = vertices.chain(grid).map(|vertex| vertex[1]);
        let (first, last) = (rows.clone().min()?, rows.max()?);
        projected.rows = first..last.saturating_add(1);
        Some(projected)
    }

    /// Add a triangle or the parts of it that are small enough.
    fn add(
        &mut self,
        view: &SphereView,
        vertices: [Vertex; 3],
        diffuse: u8,
        size: [i32; 2],
        divisions: usize,
    ) {
        if vertices.iter().all(|vertex| vertex.is_beyond) {
            return;
        }
        if let [Some(a), Some(b), Some(c)] = vertices.map(|vertex| vertex.seen)
            && a.way == b.way
            && a.way == c.way
        {
            let seen = [a, b, c];
            let extent = [0, 1].map(|axis| {
                let along = seen.map(|s| s.at[axis]);
                along.into_iter().fold(f32::MIN, f32::max)
                    - along.into_iter().fold(f32::MAX, f32::min)
            });
            if is_off_screen(&seen, size) {
                return;
            }
            if extent.iter().all(|&extent| extent <= SMALL) {
                let corners = seen.map(|s| s.vertex());
                self.triangles.push(Triangle {
                    way: a.way,
                    vertices: corners.map(|[x, y, key]| [x, y, key, 0]),
                    varying: std::array::from_fn(|i| {
                        let [u, v] = vertices[i].uv;
                        [corners[i][2] as f32, u, v]
                    }),
                    diffuse,
                });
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
        let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(p, q)| Vertex::between(view, &p, &q));
        for part in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            self.add(view, part, diffuse, size, divisions + 1);
        }
    }

    /// Draw the part inside the screen rows `rows`; `buf` holds only those.
    fn draw_rows(&self, buf: &mut [Sample], width: i32, rows: Range<i32>, way: Way) {
        if self.rows.start >= rows.end || rows.start >= self.rows.end {
            return;
        }
        for triangle in self.triangles.iter().filter(|t| t.way == way) {
            let shader = TerrainShader {
                patch: self.patch,
                diffuse: triangle.diffuse,
                water: f32::NEG_INFINITY,
                reflection: false,
            };
            let vertices = triangle.vertices.each_ref();
            let varying = &triangle.varying;
            rasterize_rows(buf, width, rows.clone(), &shader, vertices, varying, false);
        }
        if let Some((_, grid)) = self.grid.as_ref().filter(|grid| grid.0 == way) {
            draw_grid_cross(buf, width, rows, grid);
        }
    }
}

/// Whether points are all on the same side of the screen.
fn is_off_screen(seen: &[Seen], size: [i32; 2]) -> bool {
    (0..2).any(|axis| {
        seen.iter().all(|s| s.at[axis] < 0.0)
            || seen.iter().all(|s| s.at[axis] >= size[axis] as f32)
    })
}
