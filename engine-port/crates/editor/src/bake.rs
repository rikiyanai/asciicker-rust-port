//! Turning meshes into terrain: their height and the colors of their faces.

use std::collections::HashSet;
use std::sync::Arc;

use asciicker_sim::a3d::{HEIGHT_CELLS, Instance, MatCell, VISUAL_CELLS};

use crate::assets::Mesh;
use crate::automatic::{middle, sample};
use crate::brush::Paint;
use crate::document::Document;
use crate::materials::{ELEVATIONS, Material, Rgb, SHADES};
use crate::math::{HEIGHT_SCALE, Matrix, Ray, transform};
use crate::terrain::{Heights, PatchId, Visuals};
use crate::world::{self, Bbox, InstId, VISIBLE, VOLATILE};

/// Height of the ground of maps made of meshes. Where a bake leaves it there is a hole.
pub const BASELINE: u16 = 128;
/// Colors further than this from all materials get one of their own.
const COLOR_TOLERANCE: f64 = 5.0;

#[derive(Debug, Clone, Copy)]
pub struct Bake {
    pub height: bool,
    pub material: bool,
    /// Materials by the colors of the faces instead of `material_id`.
    pub vertex_colors: bool,
    /// Also lower the terrain.
    pub overwrite_height: bool,
    /// Also paint what has a material.
    pub overwrite_material: bool,
    /// Leave out faces that things go through.
    pub solid_only: bool,
    /// Meshes are looked at from this height.
    pub ray_top: f64,
    pub material_id: u8,
}

impl Default for Bake {
    fn default() -> Self {
        Self {
            height: true,
            material: true,
            vertex_colors: true,
            overwrite_height: false,
            overwrite_material: true,
            solid_only: false,
            ray_top: 65535.0,
            material_id: 1,
        }
    }
}

/// How much of an instance has become terrain, in corners of height cells under its box.
#[derive(Debug, Clone, PartialEq)]
pub struct Coverage {
    pub name: String,
    pub footprint: usize,
    pub above_baseline: usize,
    pub at_baseline: usize,
}

struct Placed {
    mesh: Arc<Mesh>,
    tm: Matrix,
    bbox: Bbox,
}

impl Document {
    /// The patches around an instance, in the order of the tree.
    fn patches_under(&self, bbox: Bbox) -> Vec<PatchId> {
        let [x0, x1, y0, y1, ..] = bbox.map(f64::from);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let radius = 0.5 * (dx * dx + dy * dy).sqrt() + VISUAL_CELLS as f64;
        let (x, y) = (0.5 * (x0 + x1), 0.5 * (y0 + y1));
        self.terrain.in_circle(x, y, radius)
    }

    fn bakeable(&self) -> Vec<InstId> {
        let is_shown = |&id: &InstId| {
            let data = self.world.get(id);
            matches!(data, Instance::Mesh { .. })
                && world::flags(data) & (VOLATILE | VISIBLE) == VISIBLE
        };
        self.world
            .listed_order()
            .into_iter()
            .filter(is_shown)
            .collect()
    }

    pub fn bake(&mut self, bake: &Bake) -> Vec<Coverage> {
        if !bake.height && !bake.material {
            return Vec::new();
        }
        let ids = self.bakeable();
        let placed: Vec<Placed> = ids
            .iter()
            .filter_map(|&id| match self.world.get(id) {
                Instance::Mesh { mesh_id, tm, .. } => Some(Placed {
                    mesh: self.library.mesh(mesh_id)?,
                    tm: *tm,
                    bbox: self.world.bbox(id),
                }),
                _ => None,
            })
            .collect();
        let mut used = self.used_materials();
        self.grouped(|document| {
            let mut seen = HashSet::new();
            for &id in &ids {
                for patch in document.patches_under(document.world.bbox(id)) {
                    if seen.insert(patch) {
                        document.bake_patch(patch, bake, &placed, &mut used);
                    }
                }
            }
        });
        if !bake.height {
            return Vec::new();
        }
        ids.iter().map(|&id| self.coverage(id)).collect()
    }

    fn bake_patch(&mut self, id: PatchId, bake: &Bake, all: &[Placed], used: &mut [bool; 256]) {
        let size = VISUAL_CELLS as f32;
        let patch = self.terrain.patch(id);
        let (x, y) = (patch.x as f32 * size, patch.y as f32 * size);
        let near: Vec<&Placed> = all
            .iter()
            .filter(|Placed { bbox, .. }| {
                bbox[1] >= x && bbox[0] <= x + size && bbox[3] >= y && bbox[2] <= y + size
            })
            .collect();
        if near.is_empty() {
            return;
        }
        let corner = [f64::from(x), f64::from(y)];
        let old = patch.clone();
        let mut heights = old.height;
        if bake.height {
            let found = rasterize(&near, corner, bake.solid_only);
            let heights = heights.as_flattened_mut().iter_mut();
            for (height, found) in heights.zip(found.as_flattened()) {
                let Some(z) = found else { continue };
                let steps = f64::from(HEIGHT_SCALE);
                let new = ((z / steps).round() * steps).clamp(0.0, 65535.0) as u16;
                if bake.overwrite_height || new > *height {
                    *height = new;
                }
            }
        }
        let mut visuals = old.visual;
        if bake.material {
            let walls = self.bake_materials(bake, &near, corner, &heights, &mut visuals, used);
            if bake.height {
                fill_around_walls(&mut visuals, &walls, bake.overwrite_material);
            }
        }
        if heights != old.height || bake.height && visuals != old.visual {
            self.edit_heights(id, |new| *new = heights);
        }
        if visuals != old.visual {
            self.edit_visuals(id, |new| *new = visuals);
        }
    }

    /// Paint what is seen from above. Returns where that is a wall.
    fn bake_materials(
        &mut self,
        bake: &Bake,
        near: &[&Placed],
        [x, y]: [f64; 2],
        heights: &Heights,
        visuals: &mut Visuals,
        used: &mut [bool; 256],
    ) -> [[bool; VISUAL_CELLS]; VISUAL_CELLS] {
        const DROP: f64 = HEIGHT_SCALE as f64 * 4.0;
        let samples: &[f64] = if bake.vertex_colors {
            &[0.5]
        } else {
            &[0.25, 0.5, 0.75]
        };
        let tilt = |sample: f64| {
            if samples.len() == 1 {
                0.0
            } else {
                0.15 * (sample * 4.0 - 2.0)
            }
        };
        let mut walls = [[false; VISUAL_CELLS]; VISUAL_CELLS];
        for (v, row) in visuals.iter_mut().enumerate() {
            for (u, visual) in row.iter_mut().enumerate() {
                let mut top: Option<(f64, Rgb)> = None;
                let mut wall: Option<(f64, Rgb)> = None;
                let higher = |than: &Option<(f64, Rgb)>, z| than.is_none_or(|(top, _)| z > top);
                for &sy in samples {
                    for &sx in samples {
                        let from = [x + u as f64 + sx, y + v as f64 + sy, bake.ray_top];
                        let mut ray = Ray::new(from, [tilt(sx), tilt(sy), -1.0]);
                        ray.positive_only = true;
                        if !hit(near, &mut ray, bake.solid_only) {
                            continue;
                        }
                        let [nx, ny, nz] = ray.normal;
                        let length = (nx * nx + ny * ny + nz * nz).sqrt();
                        let slope = if length > 1e-6 { nz / length } else { nz };
                        let found = (ray.hit[2], ray.color);
                        if slope.abs() < 0.7 && higher(&wall, found.0) {
                            wall = Some(found);
                        }
                        if higher(&top, found.0) {
                            top = Some(found);
                        }
                    }
                }
                let Some((_, color)) = top else { continue };
                walls[v][u] = wall.is_some();
                if !bake.overwrite_material && *visual & 0xff != 0 {
                    continue;
                }
                let material = if bake.vertex_colors {
                    self.material_of(wall.map_or(color, |(_, color)| color), used)
                } else {
                    bake.material_id
                };
                let (cx, cy) = (middle(u), middle(v));
                let here = sample(heights, cx, cy);
                let around = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];
                let lowest = around
                    .map(|(dx, dy)| sample(heights, cx + dx, cy + dy))
                    .into_iter()
                    .fold(here, f64::min);
                let up = here - lowest > DROP;
                *visual = Paint::Elevation(up).apply(Paint::Material(material).apply(*visual));
            }
        }
        walls
    }

    /// Which materials the terrain and the meshes use.
    pub fn used_materials(&self) -> [bool; 256] {
        let mut used = [false; 256];
        used[0] = true;
        for id in self.terrain.ids() {
            for visual in self.terrain.patch(id).visual.as_flattened() {
                used[usize::from(visual & 0xff)] = true;
            }
        }
        used
    }

    /// The material closest to a color, or a new one if none is close and one is free.
    fn material_of(&mut self, color: Rgb, used: &mut [bool; 256]) -> u8 {
        let background = |material: &Material| material.cells[0][0].bg;
        let distance = |material: &Material| {
            let bg = background(material);
            let parts = color.iter().zip(bg);
            parts
                .map(|(&a, b)| (f64::from(a) - f64::from(b)).powi(2))
                .sum::<f64>()
        };
        let known = (1..256).filter(|&i| background(&self.materials[i]) != [0; 3]);
        let nearest = known
            .map(|i| (i, distance(&self.materials[i])))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let (best, distance) = nearest.unwrap_or((1, f64::MAX));
        let unused = |i: &usize| !used[*i];
        let free = (1..256)
            .filter(unused)
            .find(|&i| background(&self.materials[i]) == [0; 3])
            .or_else(|| (1..256).find(unused));
        match free {
            Some(free) if distance > COLOR_TOLERANCE * COLOR_TOLERANCE => {
                self.edit_material(free, |material| *material = ground(color));
                used[free] = true;
                free as u8
            }
            _ => best as u8,
        }
    }

    fn coverage(&self, id: InstId) -> Coverage {
        let bbox = self.world.bbox(id);
        let [x0, x1, y0, y1, ..] = bbox.map(f64::from);
        let name = match self.world.get(id) {
            Instance::Mesh { inst_name, .. } => inst_name.clone(),
            _ => String::new(),
        };
        let mut coverage = Coverage {
            name,
            footprint: 0,
            above_baseline: 0,
            at_baseline: 0,
        };
        for patch in self.patches_under(bbox) {
            let patch = self.terrain.patch(patch);
            for (hy, row) in patch.height.iter().enumerate() {
                for (hx, &height) in row.iter().enumerate() {
                    let x = place(patch.x, hx);
                    let y = place(patch.y, hy);
                    if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                        coverage.footprint += 1;
                        coverage.above_baseline += usize::from(height > BASELINE);
                        coverage.at_baseline += usize::from(height == BASELINE);
                    }
                }
            }
        }
        coverage
    }
}

/// Where a corner of a height cell is in the world.
fn place(patch: i32, cell: usize) -> f64 {
    f64::from(patch) * VISUAL_CELLS as f64 + (cell * VISUAL_CELLS / HEIGHT_CELLS) as f64
}

/// A material for ground in one color.
fn ground(color: Rgb) -> Material {
    let mut material = Material::default();
    for (row, gl) in material.cells.iter_mut().zip(*b".:,'") {
        for (shade, cell) in row.iter_mut().enumerate() {
            let light = 1.0 - (shade as f32 / SHADES as f32) * 0.6;
            let shaded = color.map(|v| f32::from(v) * light);
            *cell = MatCell {
                bg: shaded.map(|v| v as u8),
                fg: shaded.map(|v| (f64::from(v) * 1.5).min(255.0) as u8),
                gl,
                flags: 0,
            };
        }
    }
    debug_assert_eq!(material.cells.len(), ELEVATIONS);
    material
}

/// Whether the ray, which is shortened to the nearest hit, meets any of the meshes.
fn hit(near: &[&Placed], ray: &mut Ray, solid_only: bool) -> bool {
    let mut found = false;
    for placed in near {
        let range = ray.box_range(placed.bbox.map(f64::from), 0.0);
        if range.is_some_and(|[from, to]| from.max(0.0) <= to.min(ray.reach)) {
            found |= placed.mesh.hit(&placed.tm, ray, solid_only);
        }
    }
    found
}

/// Height of the highest face over each corner of the height cells of a patch.
fn rasterize(
    near: &[&Placed],
    [px, py]: [f64; 2],
    solid_only: bool,
) -> [[Option<f64>; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1] {
    const CELL: f64 = VISUAL_CELLS as f64 / HEIGHT_CELLS as f64;
    const SIZE: f64 = VISUAL_CELLS as f64;
    let mut heights = [[None; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1];
    for placed in near {
        for face in placed.mesh.triangles(solid_only) {
            let [[x0, y0, z0], [x1, y1, z1], [x2, y2, z2]] =
                face.map(|vertex| transform(&placed.tm, vertex.pos));
            let (left, right) = (x0.min(x1.min(x2)), x0.max(x1.max(x2)));
            let (low, high) = (y0.min(y1.min(y2)), y0.max(y1.max(y2)));
            if right < px || left > px + SIZE || high < py || low > py + SIZE {
                continue;
            }
            let area = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
            if area.abs() < 1e-9 {
                continue;
            }
            let inverse = 1.0 / area;
            let cells = |from: f64, to: f64| {
                let clamp = |v: f64| v.clamp(0.0, HEIGHT_CELLS as f64) as usize;
                clamp((from / CELL).floor())..=clamp((to / CELL).ceil())
            };
            for hy in cells(low - py, high - py) {
                let y = py + hy as f64 * CELL;
                for hx in cells(left - px, right - px) {
                    let x = px + hx as f64 * CELL;
                    let b0 = ((y1 - y2) * (x - x2) + (x2 - x1) * (y - y2)) * inverse;
                    let b1 = ((y2 - y0) * (x - x2) + (x0 - x2) * (y - y2)) * inverse;
                    let b2 = 1.0 - b0 - b1;
                    if [b0, b1, b2].iter().any(|&b| b < -1e-6) {
                        continue;
                    }
                    let z = b0 * z0 + b1 * z1 + b2 * z2;
                    let height = &mut heights[hy][hx];
                    if height.is_none_or(|height| z > height) {
                        *height = Some(z);
                    }
                }
            }
        }
    }
    heights
}

/// Give what is around walls the material of the nearest wall, or else of anything near.
fn fill_around_walls(
    visuals: &mut Visuals,
    walls: &[[bool; VISUAL_CELLS]; VISUAL_CELLS],
    overwrite: bool,
) {
    const RING: i32 = 2;
    const SEARCH: i32 = 3;
    let old = *visuals;
    let around = |u: usize, v: usize, radius: i32| {
        (-radius..=radius).flat_map(move |dv| {
            (-radius..=radius).filter_map(move |du| {
                let cell = |at: usize, by: i32| {
                    at.checked_add_signed(by as isize)
                        .filter(|&at| at < VISUAL_CELLS)
                };
                Some((cell(u, du)?, cell(v, dv)?, du.abs() + dv.abs()))
            })
        })
    };
    let nearest = |u, v, only_walls: bool| {
        around(u, v, SEARCH)
            .filter(|&(u, v, _)| old[v][u] & 0xff != 0 && (walls[v][u] || !only_walls))
            .min_by_key(|&(.., distance)| distance)
            .map(|(u, v, _)| old[v][u] as u8)
    };
    for (v, row) in visuals.iter_mut().enumerate() {
        for (u, visual) in row.iter_mut().enumerate() {
            let is_free = overwrite || *visual & 0xff == 0;
            if !is_free || !around(u, v, RING).any(|(u, v, _)| walls[v][u]) {
                continue;
            }
            if let Some(id) = nearest(u, v, true).or_else(|| nearest(u, v, false)) {
                *visual = Paint::Material(id).apply(*visual);
            }
        }
    }
}
