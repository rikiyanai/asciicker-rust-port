//! The map as the characters of `asciicker_sim::movement` feel it.

use std::collections::HashMap;
use std::ops::{Add, Mul, Sub};

use asciicker_sim::movement::{Area, Face, Soup, Surroundings, TerrainPatch};

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_CELLS_PLUS_ONE, VISUAL_CELLS};
use crate::render::assembly::MeshRegistry;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;
use crate::world::instance::RuntimeInstance;

/// How much higher raised cells are for [`Surroundings::terrain_height`].
const RAISED: f32 = 16.0;
/// Bit of a material that marks raised cells.
const RAISED_BIT: u16 = 1 << 15;
/// Visual cells along a height cell.
const STEP: usize = VISUAL_CELLS / HEIGHT_CELLS;

/// The parts of a map that block the way, copied from the resources of the game.
pub struct MapSurroundings {
    /// In the order in which the quadtree is searched.
    patches: Vec<Patch>,
    /// Index in `patches` by patch coordinates.
    patch_at: HashMap<[i32; 2], usize>,
    solids: Solids,
}

struct Patch {
    corner: [i32; 2],
    heights: [[u16; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
    diag: u16,
    /// Materials of the visual cells at the corners of the height cells, which count for those.
    materials: [[u8; HEIGHT_CELLS]; HEIGHT_CELLS],
    /// A bit for every visual cell.
    raised: u64,
}

impl MapSurroundings {
    /// The bounds of the instances have to fit their meshes and sprites already.
    pub fn new(terrain: &RuntimeTerrain, world: &RuntimeWorld, meshes: &MeshRegistry) -> Self {
        let mut patches = Vec::with_capacity(terrain.patch_count);
        let mut patch_at = HashMap::with_capacity(terrain.patch_count);
        terrain.for_each_patch(|patch| {
            patch_at.insert([patch.x, patch.y], patches.len());
            patches.push(Patch {
                corner: [patch.x, patch.y].map(|p| p * VISUAL_CELLS as i32),
                heights: patch.height,
                diag: patch.diag,
                materials: std::array::from_fn(|y| {
                    std::array::from_fn(|x| patch.visual[STEP * y][STEP * x] as u8)
                }),
                raised: patch
                    .visual
                    .as_flattened()
                    .iter()
                    .rev()
                    .fold(0, |bits, cell| {
                        bits << 1 | u64::from(cell & RAISED_BIT != 0)
                    }),
            });
        });
        Self {
            patches,
            patch_at,
            solids: Solids::new(world, meshes),
        }
    }

    fn patch_below(&self, x: f64, y: f64) -> Option<&Patch> {
        let at = self.patch_at.get(&patch_coords([x, y]))?;
        Some(&self.patches[*at])
    }
}

fn patch_coords(point: [f64; 2]) -> [i32; 2] {
    point.map(|v| (v / VISUAL_CELLS as f64).floor() as i32)
}

impl Patch {
    fn is_raised(&self, x: usize, y: usize) -> bool {
        self.raised >> (x + y * VISUAL_CELLS) & 1 != 0
    }

    /// The visual cells as in the map, without what does not matter here.
    fn visual(&self) -> [[u16; VISUAL_CELLS]; VISUAL_CELLS] {
        std::array::from_fn(|y| {
            std::array::from_fn(|x| {
                let raised = if self.is_raised(x, y) { RAISED_BIT } else { 0 };
                let is_corner = x % STEP == 0 && y % STEP == 0;
                let material = is_corner.then(|| self.materials[y / STEP][x / STEP]);
                raised | u16::from(material.unwrap_or(0))
            })
        })
    }

    /// Raw height at the place `[fx, fy]` of a cell. C++ calculates in the precision of the caller.
    fn height<T>(&self, [col, row]: [usize; 2], [fx, fy]: [T; 2]) -> T
    where
        T: Copy + From<u16> + PartialOrd + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
    {
        let one = T::from(1);
        let h = |r: usize, c: usize| T::from(self.heights[row + r][col + c]);
        let (h00, h10, h01, h11) = (h(0, 0), h(0, 1), h(1, 0), h(1, 1));
        if (self.diag >> (row * HEIGHT_CELLS + col)) & 1 != 0 {
            if fx + fy <= one {
                h00 + (h10 - h00) * fx + (h01 - h00) * fy
            } else {
                h11 + (h01 - h11) * (one - fx) + (h10 - h11) * (one - fy)
            }
        } else if fx <= fy {
            h00 + (h11 - h01) * fx + (h01 - h00) * fy
        } else {
            h00 + (h10 - h00) * fx + (h11 - h10) * fy
        }
    }
}

impl Surroundings for MapSurroundings {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let corner =
            |side: f64| patch_coords([0, 1].map(|i| area.center[i] + side * area.reach[i]));
        let ([x0, y0], [x1, y1]) = (corner(-1.0), corner(1.0));
        let mut near: Vec<usize> = (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| [x, y]))
            .filter_map(|at| self.patch_at.get(&at).copied())
            .collect();
        near.sort_unstable();
        for i in near {
            let patch = &self.patches[i];
            soup.add_patch(&TerrainPatch {
                corner: patch.corner,
                heights: &patch.heights,
                visual: &patch.visual(),
                diag: patch.diag,
            });
        }
        self.solids.collect(area, soup);
    }

    fn terrain_height(&self, x: f32, y: f32) -> Option<f32> {
        let patch = self.patch_below(x.into(), y.into())?;
        let place = [x, y].map(|v| v.rem_euclid(VISUAL_CELLS as f32));
        let cell = place.map(|v| (v as usize / 2).min(HEIGHT_CELLS - 1));
        let rest = [0, 1].map(|i| place[i] * 0.5 - cell[i] as f32);
        let height = patch.height(cell, rest);
        let [vx, vy] = place.map(|v| (v as usize).min(VISUAL_CELLS - 1));
        Some(if patch.is_raised(vx, vy) {
            height + RAISED
        } else {
            height
        })
    }

    fn ground_below(&self, x: f64, y: f64) -> Option<f32> {
        let patch = self.patch_below(x, y)?;
        let place = [x, y].map(|v| v.rem_euclid(VISUAL_CELLS as f64));
        let cell = place.map(|v| (v as usize / 2).min(HEIGHT_CELLS - 1));
        let rest = [0, 1].map(|i| place[i] * 0.5 - cell[i] as f64);
        Some(patch.height(cell, rest) as f32)
    }
}

/// Bounds in single precision, as C++ keeps them: `[min, max]` of every axis.
type Bounds = [[f32; 2]; 3];

fn union(a: &Bounds, b: &Bounds) -> Bounds {
    std::array::from_fn(|i| [a[i][0].min(b[i][0]), a[i][1].max(b[i][1])])
}

fn touches(area: &Area, bounds: &Bounds) -> bool {
    area.touches([bounds[0][0], bounds[1][0]], [bounds[0][1], bounds[1][1]])
}

/// The meshes of a map in a tree that is searched in the same order as that of C++.
///
/// [`RuntimeWorld`] splits its tree differently, which does not matter for drawing.
struct Solids {
    /// Those outside the tree come last.
    solids: Vec<Solid>,
    nodes: Vec<Node>,
    root: Option<usize>,
    /// Number of solids in the tree.
    in_tree: usize,
}

struct Solid {
    bounds: Bounds,
    /// Empty for sprites, which only shape the tree.
    faces: Vec<Face>,
}

struct Node {
    bounds: Bounds,
    content: Content,
}

enum Content {
    /// Indices of the children in `nodes`.
    Split([usize; 2]),
    /// A range of `solids`.
    Leaf(std::ops::Range<usize>),
}

impl Solids {
    fn new(world: &RuntimeWorld, meshes: &MeshRegistry) -> Self {
        let mut in_tree = Vec::new();
        let mut outside = Vec::new();
        for instance in &world.instances {
            let faces = match instance {
                RuntimeInstance::Mesh { mesh_id, .. } if meshes.walk_through.contains(mesh_id) => {
                    continue;
                }
                RuntimeInstance::Mesh { mesh_id, tm, .. } => match meshes.loaded.get(mesh_id) {
                    Some(mesh) => placed_faces(mesh, tm),
                    None => continue,
                },
                RuntimeInstance::Sprite { .. } => Vec::new(),
                RuntimeInstance::Item { .. } => continue,
            };
            let b = instance.bbox().map(|v| v as f32);
            let solid = Solid {
                bounds: [[b[0], b[1]], [b[2], b[3]], [b[4], b[5]]],
                faces,
            };
            if instance.uses_tree() {
                in_tree.push(solid);
            } else {
                outside.push(solid);
            }
        }

        let mut solids = Self {
            solids: Vec::with_capacity(in_tree.len() + outside.len()),
            nodes: Vec::new(),
            root: None,
            in_tree: in_tree.len(),
        };
        if !in_tree.is_empty() {
            solids.root = Some(solids.add_node(in_tree));
        }
        solids.solids.extend(outside);
        solids
    }

    /// Port of C++ `World::SplitBSP`.
    fn add_node(&mut self, mut solids: Vec<Solid>) -> usize {
        let split = best_split(&mut solids);
        let bounds = solids[1..]
            .iter()
            .fold(solids[0].bounds, |all, solid| union(&all, &solid.bounds));
        let content = match split {
            Some((axis, count)) => {
                sort_along(&mut solids, axis);
                let rest = solids.split_off(count);
                Content::Split([self.add_node(solids), self.add_node(rest)])
            }
            None => {
                let start = self.solids.len();
                self.solids.extend(solids);
                Content::Leaf(start..self.solids.len())
            }
        };
        self.nodes.push(Node { bounds, content });
        self.nodes.len() - 1
    }

    fn collect(&self, area: &Area, soup: &mut Soup) {
        if let Some(root) = self.root {
            self.collect_node(&self.nodes[root], area, soup);
        }
        collect_solids(&self.solids[self.in_tree..], area, soup);
    }

    fn collect_node(&self, node: &Node, area: &Area, soup: &mut Soup) {
        if !touches(area, &node.bounds) {
            return;
        }
        match &node.content {
            Content::Leaf(range) => collect_solids(&self.solids[range.clone()], area, soup),
            Content::Split(children) => {
                let [a, b] = children.map(|child| &self.nodes[child]);
                let distance = |node: &Node| {
                    let [dx, dy] = [0, 1].map(|i| {
                        let [min, max] = node.bounds[i];
                        area.center[i] - 0.5 * (min + max) as f64
                    });
                    dx * dx + dy * dy
                };
                let (near, far) = if distance(b) < distance(a) {
                    (b, a)
                } else {
                    (a, b)
                };
                self.collect_node(near, area, soup);
                self.collect_node(far, area, soup);
            }
        }
    }
}

fn collect_solids(solids: &[Solid], area: &Area, soup: &mut Soup) {
    for Solid { bounds, faces } in solids {
        let [[x0, x1], [y0, y1], _] = *bounds;
        if touches(area, bounds) && area.touches_circle([x0, y0], [x1, y1]) {
            soup.add_faces(faces);
        }
    }
}

fn sort_along(solids: &mut [Solid], axis: usize) {
    let center = |solid: &Solid| solid.bounds[axis][0] + solid.bounds[axis][1];
    solids.sort_by(|a, b| center(a).total_cmp(&center(b)));
}

/// The axis and the number of solids on the lower side of the cheapest split. `None` if
/// it is cheaper to keep all together. Leaves the solids sorted by height.
fn best_split(solids: &mut [Solid]) -> Option<(usize, usize)> {
    let area = |b: &Bounds| {
        let [dx, dy, dz] = b.map(|[min, max]| max - min);
        dx * dy * 16.0 + dy * dz + dz * dx
    };
    let count = solids.len();
    let mut best: Option<(f32, usize, usize)> = None;
    let mut whole = 0.0;
    for axis in 0..3 {
        sort_along(solids, axis);
        let mut lower = solids[0].bounds;
        let lower_areas: Vec<f32> = solids
            .iter()
            .map(|solid| {
                lower = union(&lower, &solid.bounds);
                area(&lower)
            })
            .collect();
        whole = lower_areas[count - 1];
        let mut upper = solids[count - 1].bounds;
        for i in (1..count).rev() {
            upper = union(&upper, &solids[i].bounds);
            let cost = lower_areas[i - 1] * i as f32 + area(&upper) * (count - i) as f32;
            if best.is_none_or(|(least, ..)| cost < least) {
                best = Some((cost, axis, i));
            }
        }
    }
    best.filter(|(cost, ..)| cost + whole * 2.0 <= whole * count as f32)
        .map(|(_, axis, i)| (axis, i))
}

/// The faces of a mesh that block the way, in world coordinates.
fn placed_faces(mesh: &AkmMesh, tm: &[f64; 16]) -> Vec<Face> {
    let faces = mesh.faces.iter().filter_map(|face| {
        let corners = face.indices.map(|i| mesh.vertices.get(i as usize));
        let [Some(a), Some(b), Some(c)] = corners else {
            return None;
        };
        let place = |v: [f32; 3]| {
            let [x, y, z] = v.map(f64::from);
            [0, 1, 2].map(|i| (tm[i] * x + tm[4 + i] * y + tm[8 + i] * z + tm[12 + i]) as f32)
        };
        Face::new(
            [a, b, c].map(|v| place([v.x, v.y, v.z])),
            [a, b, c].map(|v| [v.r, v.g, v.b, v.alpha]),
        )
    });
    faces.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_terrain::{A3dTerrain, TerrainPatch as ParsedPatch};

    /// A single patch that rises by 10 per cell to the east.
    fn slope(diag: u16) -> MapSurroundings {
        let mut visual = [[0; VISUAL_CELLS]; VISUAL_CELLS];
        visual[0][1] = RAISED_BIT;
        slope_with(diag, visual)
    }

    fn slope_with(diag: u16, visual: [[u16; VISUAL_CELLS]; VISUAL_CELLS]) -> MapSurroundings {
        let terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
            patches: vec![ParsedPatch {
                x: -1,
                y: 0,
                height: [[100, 110, 120, 130, 140]; HEIGHT_CELLS_PLUS_ONE],
                visual,
                diag,
            }],
        });
        MapSurroundings::new(&terrain, &RuntimeWorld::default(), &MeshRegistry::default())
    }

    #[test]
    fn heights_are_interpolated_between_the_grid_points() {
        for map in [slope(0), slope(0xFFFF)] {
            assert_eq!(map.terrain_height(-8.0, 0.0), Some(100.0));
            assert_eq!(map.terrain_height(-5.0, 6.5), Some(115.0));
            assert_eq!(map.terrain_height(0.0, 0.0), None, "beside the map");
        }
    }

    #[test]
    fn patches_keep_the_cells_that_count() {
        let cell = |x: usize, y: usize| {
            let raised = if (x * y + x) % 3 == 1 { RAISED_BIT } else { 0 };
            raised | (x * 29 + y * 31) as u16 & 0xFF
        };
        let map = slope_with(
            0,
            std::array::from_fn(|y| std::array::from_fn(|x| cell(x, y))),
        );
        let visual = map.patches[0].visual();
        for (y, x) in (0..VISUAL_CELLS).flat_map(|y| (0..VISUAL_CELLS).map(move |x| (y, x))) {
            let is_corner = x % 2 == 0 && y % 2 == 0;
            let kept = if is_corner { !0 } else { RAISED_BIT };
            assert_eq!(visual[y][x], cell(x, y) & kept, "{x}, {y}");
        }
    }

    #[test]
    fn only_the_terrain_height_includes_raised_cells() {
        let map = slope(0);
        assert_eq!(map.terrain_height(-6.5, 0.5), Some(107.5 + RAISED));
        assert_eq!(map.ground_below(-6.5, 0.5), Some(107.5));
    }
}
