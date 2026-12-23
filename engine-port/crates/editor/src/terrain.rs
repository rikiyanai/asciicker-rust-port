//! The terrain while it is edited, port of `terrain.cpp`.
//!
//! C++ keeps the patches in a quadtree. Here they are in a map, but [`Terrain`] tracks the
//! origin and the size the tree would have, because these decide the order in which patches
//! are visited, saved and drawn random numbers for.

use std::collections::HashMap;

use asciicker_sim::a3d::{HEIGHT_CELLS, TerrainPatch, VISUAL_CELLS};

use crate::math::{Ray, next_revision};

/// Material of new patches.
const NEW_VISUAL: u16 = 0x0101;
const CELLS: i32 = HEIGHT_CELLS as i32;

pub type Heights = [[u16; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1];
pub type Visuals = [[u16; VISUAL_CELLS]; VISUAL_CELLS];

/// Names a patch for as long as the document lives, also while it is deleted but can be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PatchId(u32);

#[derive(Debug, Clone)]
pub struct Terrain {
    all: Vec<TerrainPatch>,
    attached: HashMap<(i32, i32), PatchId>,
    /// Position of patch (0, 0) from the corner of the tree.
    origin: (i32, i32),
    /// The tree covers 2^level patches in both directions.
    level: u32,
    /// Another one after each change, for those who draw it.
    pub revision: u64,
    /// The revision at its beginning, which tells it from other maps.
    pub first_revision: u64,
}

impl Default for Terrain {
    fn default() -> Self {
        let revision = next_revision();
        Self {
            all: Vec::new(),
            attached: HashMap::new(),
            origin: (0, 0),
            level: 0,
            revision,
            first_revision: revision,
        }
    }
}

impl Terrain {
    /// The patches of a file, with the diagonals as C++ has them after loading.
    pub fn load(patches: &[TerrainPatch]) -> Self {
        let mut terrain = Self::default();
        for from in patches {
            let id = terrain.add(from.x, from.y, 0);
            let patch = terrain.patch_mut(id);
            patch.visual = from.visual;
            patch.height = from.height;
            terrain.update_heights(id);
            terrain.patch_mut(id).diag = from.diag;
        }
        terrain
    }

    pub fn patch(&self, id: PatchId) -> &TerrainPatch {
        &self.all[id.0 as usize]
    }

    /// Call [`Self::update_heights`] after changing heights.
    pub fn patch_mut(&mut self, id: PatchId) -> &mut TerrainPatch {
        self.revision = next_revision();
        &mut self.all[id.0 as usize]
    }

    pub fn get(&self, x: i32, y: i32) -> Option<PatchId> {
        self.attached.get(&(x, y)).copied()
    }

    pub fn len(&self) -> usize {
        self.attached.len()
    }

    pub fn is_empty(&self) -> bool {
        self.attached.is_empty()
    }

    /// All patches in the order of the tree, which is that of a saved file.
    pub fn ids(&self) -> Vec<PatchId> {
        self.in_tree_order(self.attached.values().copied().collect())
    }

    fn in_tree_order(&self, mut ids: Vec<PatchId>) -> Vec<PatchId> {
        ids.sort_by_key(|&id| {
            let patch = self.patch(id);
            interleave(patch.x + self.origin.0) | interleave(patch.y + self.origin.1) << 1
        });
        ids
    }

    /// The patches that a circle touches, in the order of the tree.
    pub fn in_circle(&self, x: f64, y: f64, r: f64) -> Vec<PatchId> {
        if r <= 0.0 {
            return Vec::new();
        }
        let size = VISUAL_CELLS as f64;
        let touches = |patch: &TerrainPatch| {
            let (x0, y0) = (f64::from(patch.x) * size, f64::from(patch.y) * size);
            let (x1, y1) = (x0 + size, y0 + size);
            let corner = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                .iter()
                .any(|(cx, cy)| (x - cx) * (x - cx) + (y - cy) * (y - cy) < r * r);
            corner
                || (y0..=y1).contains(&y) && (x0 - r..=x1 + r).contains(&x)
                || (x0..=x1).contains(&x) && (y0 - r..=y1 + r).contains(&y)
        };
        let range = |at: f64| {
            let of = |v: f64| (v / size).floor().clamp(-2e9, 2e9) as i32;
            (of(at - r) - 1, of(at + r) + 1)
        };
        let ((left, right), (low, high)) = (range(x), range(y));
        let area =
            (i64::from(right) - i64::from(left) + 1) * (i64::from(high) - i64::from(low) + 1);
        let found = if area > self.attached.len() as i64 {
            let ids = self.attached.values().copied();
            ids.filter(|&id| touches(self.patch(id))).collect()
        } else {
            (low..=high)
                .flat_map(|y| (left..=right).filter_map(move |x| self.get(x, y)))
                .filter(|&id| touches(self.patch(id)))
                .collect()
        };
        self.in_tree_order(found)
    }

    pub fn limits(&self, id: PatchId) -> (u16, u16) {
        let heights = self.patch(id).height.as_flattened();
        let low = heights.iter().copied().min().unwrap_or(0);
        (low, heights.iter().copied().max().unwrap_or(0))
    }

    /// Lowest and highest point of all patches.
    pub fn height_range(&self) -> Option<(u16, u16)> {
        self.attached
            .values()
            .map(|&id| self.limits(id))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// First and last patch in both directions: `[x0, y0, x1, y1]`.
    pub fn bounds(&self) -> Option<[i32; 4]> {
        self.attached
            .keys()
            .map(|&(x, y)| [x, y, x, y])
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
    }

    /// Add a patch that continues its neighbors; `z` is the height of corners without one.
    /// If there is a patch already, it stays as it is.
    pub fn add(&mut self, x: i32, y: i32, z: u16) -> PatchId {
        if let Some(id) = self.get(x, y) {
            return id;
        }
        let first = self.is_empty();
        self.grow(x, y);
        let id = PatchId(self.all.len() as u32);
        self.all.push(TerrainPatch {
            x,
            y,
            visual: [[NEW_VISUAL; VISUAL_CELLS]; VISUAL_CELLS],
            height: [[z; HEIGHT_CELLS + 1]; HEIGHT_CELLS + 1],
            diag: 0,
        });
        self.attached.insert((x, y), id);
        self.revision = next_revision();
        if !first {
            self.continue_neighbors(id, z);
            self.settle_diagonals(id);
        }
        id
    }

    /// Take a patch out of the terrain. [`Self::attach`] puts it back.
    pub fn detach(&mut self, id: PatchId) -> bool {
        let (x, y) = (self.patch(id).x, self.patch(id).y);
        if self.get(x, y) != Some(id) {
            return false;
        }
        self.attached.remove(&(x, y));
        self.shrink();
        self.revision = next_revision();
        true
    }

    pub fn attach(&mut self, id: PatchId) -> bool {
        let (x, y) = (self.patch(id).x, self.patch(id).y);
        if self.get(x, y).is_some() {
            return false;
        }
        self.grow(x, y);
        self.attached.insert((x, y), id);
        self.revision = next_revision();
        true
    }

    /// Move the whole terrain by patches. Returns false if it would go too far away.
    pub fn translate(&mut self, dx: i32, dy: i32) -> bool {
        const FAR: i32 = 1 << 24;
        let fits = |[x0, y0, x1, y1]: [i32; 4]| {
            let inside = |v: i32, d: i32| v.checked_add(d).is_some_and(|v| v.abs() <= FAR);
            inside(x0, dx) && inside(x1, dx) && inside(y0, dy) && inside(y1, dy)
        };
        if !self.bounds().is_none_or(fits) {
            return false;
        }
        // Also those that undo can bring back.
        for patch in &mut self.all {
            patch.x += dx;
            patch.y += dy;
        }
        let moved = self.attached.drain();
        self.attached = moved.map(|((x, y), id)| ((x + dx, y + dy), id)).collect();
        self.origin = (self.origin.0 - dx, self.origin.1 - dy);
        self.revision = next_revision();
        true
    }

    /// Extend the tree until it holds (x, y). C++ makes the old root one of the four children
    /// of a new one, on the side that is further from the new patch.
    fn grow(&mut self, x: i32, y: i32) {
        if self.is_empty() {
            self.origin = (-x, -y);
            self.level = 0;
            return;
        }
        loop {
            let range = 1 << self.level;
            let (x, y) = (x + self.origin.0, y + self.origin.1);
            let (right, up) = if x < 0 {
                (true, 2 * y < range)
            } else if y < 0 {
                (2 * x < range, true)
            } else if x >= range {
                (false, 2 * y <= range)
            } else if y >= range {
                (2 * x <= range, false)
            } else {
                return;
            };
            if right {
                self.origin.0 += range;
            }
            if up {
                self.origin.1 += range;
            }
            self.level += 1;
        }
    }

    /// Cut the tree to the smallest one that holds all patches.
    fn shrink(&mut self) {
        let Some([x0, y0, x1, y1]) = self.bounds() else {
            return;
        };
        while self.level > 0 {
            let half = 1 << (self.level - 1);
            let (left, right) = (x0 + self.origin.0 >= half, x1 + self.origin.0 >= half);
            let (low, high) = (y0 + self.origin.1 >= half, y1 + self.origin.1 >= half);
            if left != right || low != high {
                return;
            }
            self.level -= 1;
            if left {
                self.origin.0 -= half;
            }
            if low {
                self.origin.1 -= half;
            }
        }
    }

    /// Give a new patch the edges of its neighbors and something smooth between them.
    fn continue_neighbors(&mut self, id: PatchId, z: u16) {
        const N: usize = HEIGHT_CELLS;
        let (x, y) = (self.patch(id).x, self.patch(id).y);
        let near = |dx, dy| self.get(x + dx, y + dy).map(|id| self.patch(id).height);
        let mut height = [[0u16; N + 1]; N + 1];
        // In this order, as the later ones win at the corners.
        let corners = [near(-1, -1), near(1, -1), near(1, 1), near(-1, 1)];
        let sides = [near(0, -1), near(1, 0), near(0, 1), near(-1, 0)];
        if let Some(from) = corners[0] {
            height[0][0] = from[N][N];
        }
        if let Some(from) = sides[0] {
            height[0] = from[N];
        }
        if let Some(from) = corners[1] {
            height[0][N] = from[N][0];
        }
        if let Some(from) = sides[1] {
            for (row, from) in height.iter_mut().zip(from) {
                row[N] = from[0];
            }
        }
        if let Some(from) = corners[2] {
            height[N][N] = from[0][0];
        }
        if let Some(from) = sides[2] {
            height[N] = from[0];
        }
        if let Some(from) = corners[3] {
            height[N][0] = from[0][N];
        }
        if let Some(from) = sides[3] {
            for (row, from) in height.iter_mut().zip(from) {
                row[0] = from[N];
            }
        }
        let has =
            |i: usize| corners[i].is_some() || sides[i].is_some() || sides[(i + 3) % 4].is_some();
        for (i, (cy, cx)) in [(0, 0), (0, N), (N, N), (N, 0)].into_iter().enumerate() {
            if !has(i) {
                height[cy][cx] = z;
            }
        }
        // Straight lines along the sides without a neighbor.
        let between = |h0: u16, h1: u16, i: usize| {
            ((h0 as usize * (N - i) + h1 as usize * i + N / 2) / N) as u16
        };
        for i in 1..N {
            for (side, y) in [(0, 0), (2, N)] {
                if sides[side].is_none() {
                    height[y][i] = between(height[y][0], height[y][N], i);
                }
            }
            for (side, x) in [(1, N), (3, 0)] {
                if sides[side].is_none() {
                    height[i][x] = between(height[0][x], height[N][x], i);
                }
            }
        }
        for y in 1..N {
            for x in 1..N {
                let (mut sum, mut total) = (0.0, 0.0);
                let mut take = |ex: usize, ey: usize| {
                    let (dx, dy) = (x as i32 - ex as i32, y as i32 - ey as i32);
                    let weight = 1.0 / f64::from(dx * dx + dy * dy).sqrt();
                    total += weight;
                    sum += f64::from(height[ey][ex]) * weight;
                };
                for e in 0..N {
                    take(e, 0);
                    take(N, e);
                    take(N - e, N);
                    take(0, N - e);
                }
                height[y][x] = (sum / total).round() as i32 as u16;
            }
        }
        self.patch_mut(id).height = height;
    }

    /// To be called after changing the heights of a patch: turns the diagonals of its cells
    /// and of those around it to fit.
    pub fn update_heights(&mut self, id: PatchId) {
        self.revision = next_revision();
        self.settle_diagonals(id);
    }

    /// Port of `Tap3x3::Update`.
    fn settle_diagonals(&mut self, id: PatchId) {
        let (px, py) = (self.patch(id).x, self.patch(id).y);
        let near: [[Option<PatchId>; 3]; 3] = std::array::from_fn(|y| {
            std::array::from_fn(|x| match (x, y) {
                (1, 1) => Some(id),
                _ => self.get(px + x as i32 - 1, py + y as i32 - 1),
            })
        });
        const W: usize = HEIGHT_CELLS + 5;
        let samples: [[i32; W]; W] = std::array::from_fn(|y| {
            std::array::from_fn(|x| {
                let (px, u) = locate(x as i32 - 2, CELLS + 1);
                let (py, v) = locate(y as i32 - 2, CELLS + 1);
                let height = match near[py][px] {
                    Some(patch) => self.patch(patch).height[v][u],
                    None => {
                        let nearest = |side, cell| [0, cell, HEIGHT_CELLS][side];
                        self.patch(id).height[nearest(py, v)][nearest(px, u)]
                    }
                };
                height.into()
            })
        });
        for y in -1..=CELLS {
            for x in -1..=CELLS {
                let at = |dx: i32, dy: i32| samples[(y + dy + 2) as usize][(x + dx + 2) as usize];
                let c0 = at(2, 2) + at(1, 2) + at(2, 1) + at(-1, -1) + at(-1, 0) + at(0, -1)
                    - at(0, 0)
                    - at(1, 1)
                    - at(1, 0) * 2
                    - at(0, 1) * 2;
                let c1 = at(-1, 2) + at(-1, 1) + at(0, 2) + at(2, -1) + at(1, -1) + at(2, 0)
                    - at(0, 1)
                    - at(1, 0)
                    - at(0, 0) * 2
                    - at(1, 1) * 2;
                let (px, u) = locate(x, CELLS);
                let (py, v) = locate(y, CELLS);
                if let Some(patch) = near[py][px] {
                    let diag = &mut self.all[patch.0 as usize].diag;
                    let bit = 1 << (u + v * HEIGHT_CELLS);
                    if c0.abs() > c1.abs() {
                        *diag |= bit;
                    } else {
                        *diag &= !bit;
                    }
                }
            }
        }
    }

    /// Height of the triangle at (u, v) of a patch, both from 0 to 1.
    pub fn height_at(&self, id: PatchId, u: f64, v: f64) -> f64 {
        let patch = self.patch(id);
        let split = |t: f64| {
            let t = t.clamp(0.0, 1.0) * HEIGHT_CELLS as f64;
            let cell = (t as usize).min(HEIGHT_CELLS - 1);
            (cell, t - cell as f64)
        };
        let ((x, u), (y, v)) = (split(u), split(v));
        let h = |dx: usize, dy: usize| i32::from(patch.height[y + dy][x + dx]);
        let slope = |a: i32, b: i32| f64::from(a - b);
        if patch.diag & 1 << (x + y * HEIGHT_CELLS) != 0 {
            if u + v < 1.0 {
                f64::from(h(0, 0)) + u * slope(h(1, 0), h(0, 0)) + v * slope(h(0, 1), h(0, 0))
            } else {
                f64::from(h(1, 1))
                    + (1.0 - u) * slope(h(0, 1), h(1, 1))
                    + (1.0 - v) * slope(h(1, 0), h(1, 1))
            }
        } else if u - v > 0.0 {
            f64::from(h(1, 0)) + (1.0 - u) * slope(h(0, 0), h(1, 0)) + v * slope(h(1, 1), h(1, 0))
        } else {
            f64::from(h(0, 1)) + u * slope(h(1, 1), h(0, 1)) + (1.0 - v) * slope(h(0, 0), h(0, 1))
        }
    }

    /// Height of the terrain at a place of the world.
    pub fn height_at_world(&self, x: f64, y: f64) -> Option<f64> {
        let size = VISUAL_CELLS as f64;
        let (px, py) = ((x / size).floor(), (y / size).floor());
        let id = self.get(px as i32, py as i32)?;
        Some(self.height_at(id, x / size - px, y / size - py))
    }

    /// The nearest patch on a ray, which is shortened to end there.
    pub fn hit(&self, ray: &mut Ray) -> Option<PatchId> {
        const SIZE: f64 = VISUAL_CELLS as f64;
        const CELL: f64 = SIZE / HEIGHT_CELLS as f64;
        let mut near: Vec<PatchId> = self.attached.values().copied().collect();
        near.retain(|&id| {
            let patch = self.patch(id);
            let (x, y) = (f64::from(patch.x) * SIZE, f64::from(patch.y) * SIZE);
            // Only the few patches under the ray need their heights looked at.
            ray.meets_box([x, x + SIZE, y, y + SIZE, 0.0, 65535.0])
        });
        let mut found = None;
        for id in self.in_tree_order(near) {
            let patch = self.patch(id);
            let (x, y) = (f64::from(patch.x) * SIZE, f64::from(patch.y) * SIZE);
            for cy in 0..HEIGHT_CELLS {
                for cx in 0..HEIGHT_CELLS {
                    let v: [[f64; 3]; 4] = std::array::from_fn(|i| {
                        let (cx, cy) = (cx + i % 2, cy + i / 2);
                        let height = f64::from(patch.height[cy][cx]);
                        [x + cx as f64 * CELL, y + cy as f64 * CELL, height]
                    });
                    let triangles = if patch.diag & 1 << (cx + cy * HEIGHT_CELLS) != 0 {
                        [[v[2], v[0], v[1]], [v[2], v[1], v[3]]]
                    } else {
                        [[v[0], v[3], v[2]], [v[0], v[1], v[3]]]
                    };
                    for triangle in triangles {
                        if ray.triangle(triangle).is_some() {
                            found = Some(id);
                        }
                    }
                }
            }
        }
        found
    }
}

/// Which of the three patches along an axis has `cell`, and where in it.
fn locate(cell: i32, end: i32) -> (usize, usize) {
    if cell < 0 {
        (0, (cell + CELLS) as usize)
    } else if cell >= end {
        (2, (cell - CELLS) as usize)
    } else {
        (1, cell as usize)
    }
}

/// Spread the bits of `v` to the even positions.
fn interleave(v: i32) -> u64 {
    let mut v = v as u32 as u64;
    v = (v | v << 16) & 0x0000_ffff_0000_ffff;
    v = (v | v << 8) & 0x00ff_00ff_00ff_00ff;
    v = (v | v << 4) & 0x0f0f_0f0f_0f0f_0f0f;
    v = (v | v << 2) & 0x3333_3333_3333_3333;
    (v | v << 1) & 0x5555_5555_5555_5555
}
