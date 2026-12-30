//! Static terrain shadows.
//!
//! Port of the C++ `DarkUpdater` (terrain.cpp). Every visual cell gets a bit that
//! tells whether terrain, a mesh, a sprite or an item stands between its center and the light. The
//! light never moves, so this runs when a map or its meshes are loaded, not per frame.

use std::collections::HashMap;

use crate::asset_loader::akm_mesh::{AkmMesh, FACES_PER_GROUP};
use crate::asset_loader::constants::SPRITE_TRANSPARENT_INDEX;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::render::parallel::par_fill_cells;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::sprite_blit::SPRITE_CELL_HEIGHT;
use crate::render::types::AnsiCell;
use crate::world::RuntimeWorld;
use crate::world::bsp::ray_intersects_bbox;
use crate::world::instance::{Bbox, RuntimeInstance, transformed_bbox};

use super::RuntimeTerrain;
use super::patch_runtime::RuntimePatch;

/// Direction toward the light, in world units. Same light as `GameCamera::light_dir`.
pub const LIGHT_DIR: [f64; 3] = [1.0, 0.0, 1.0];

/// Terrain has to rise this far above a cell to shade it (C++ `HEIGHT_SCALE/4`).
const TERRAIN_TOLERANCE: f64 = HEIGHT_SCALE as f64 / 4.0;

type Triangle = [[f64; 3]; 3];

/// An instance that can stand in the light.
struct Occluder {
    bbox: Bbox,
    shape: Shape,
}

enum Shape {
    /// Its triangles are only placed for the patches near them. Those of all meshes of the town
    /// of Numabe took 118 MB.
    Mesh {
        name: String,
        tm: Box<[f64; 16]>,
    },
    Sprite(SpriteOccluder),
    /// Items are boxes for the light (C++ `ItemInst::Hit`).
    Item,
}

/// How many patches are done between two calls of `on_step`.
pub const PATCHES_PER_STEP: usize = 512;

/// Recompute the `dark` bits of every patch, see [`ShadowPass`].
pub fn update_terrain_dark(
    terrain: &mut RuntimeTerrain,
    world: &RuntimeWorld,
    meshes: &HashMap<String, AkmMesh>,
    sprites: &HashMap<String, SpriteAtlas>,
    light_dir: [f64; 3],
    on_step: impl Fn(),
) {
    let mut pass = ShadowPass::new(terrain, world, meshes, sprites, light_dir);
    while pass.pending() > 0 {
        pass.advance(terrain, meshes, PATCHES_PER_STEP);
        on_step();
    }
}

fn patches(terrain: &RuntimeTerrain) -> Vec<(i32, i32)> {
    let mut patches = Vec::new();
    terrain.for_each_patch(|patch| patches.push((patch.x, patch.y)));
    patches
}

fn checksum(patches: &[(i32, i32)]) -> u32 {
    let mut crc = flate2::Crc::new();
    for (x, y) in patches {
        crc.update(&x.to_le_bytes());
        crc.update(&y.to_le_bytes());
    }
    crc.sum()
}

/// The shadows on a map, for [`ShadowPass::restore`]. A browser needs more than a minute to compute
/// those of the town of Numabe.
pub fn stored(terrain: &RuntimeTerrain) -> Vec<u8> {
    let mut shadows = checksum(&patches(terrain)).to_le_bytes().to_vec();
    terrain.for_each_patch(|patch| shadows.extend(patch.dark.to_le_bytes()));
    shadows
}

/// The shadows of a map, computed in steps.
pub struct ShadowPass {
    occluders: Lanes,
    dir: [f64; 3],
    patches: Vec<(i32, i32)>,
    /// How many of the patches have their shadows.
    done: usize,
}

impl ShadowPass {
    /// `light_dir` points toward the light and must point up. Meshes missing from
    /// `meshes` and sprites missing from `sprites` cast no shadow.
    pub fn new(
        terrain: &RuntimeTerrain,
        world: &RuntimeWorld,
        meshes: &HashMap<String, AkmMesh>,
        sprites: &HashMap<String, SpriteAtlas>,
        light_dir: [f64; 3],
    ) -> Self {
        assert!(light_dir[2] > 0.0, "the light must be above the terrain");
        let dir = [
            light_dir[0],
            light_dir[1],
            light_dir[2] * HEIGHT_SCALE as f64,
        ];
        let patches = patches(terrain);
        Self {
            occluders: Lanes::new(collect_occluders(world, meshes, sprites, dir), dir),
            dir,
            patches,
            done: 0,
        }
    }

    /// Nothing is left to do.
    fn finished() -> Self {
        Self {
            occluders: Lanes::new(Vec::new(), [0.0, 0.0, 1.0]),
            dir: [0.0, 0.0, 1.0],
            patches: Vec::new(),
            done: 0,
        }
    }

    /// Puts the shadows on a map that [`stored`] has written for it. `None` if they are those of
    /// another map.
    pub fn restore(terrain: &mut RuntimeTerrain, shadows: &[u8]) -> Option<Self> {
        let patches = patches(terrain);
        let (sum, shadows) = shadows.split_first_chunk()?;
        let is_same = u32::from_le_bytes(*sum) == checksum(&patches);
        if !is_same || shadows.len() != patches.len() * 8 {
            return None;
        }
        for (&(x, y), dark) in patches.iter().zip(shadows.as_chunks().0) {
            terrain.patch_at_mut(x, y)?.dark = u64::from_le_bytes(*dark);
        }
        Some(Self::finished())
    }

    /// How many patches are not done.
    pub fn pending(&self) -> usize {
        self.patches.len() - self.done
    }

    /// Put the shadows on the next patches, computed on all processors. `meshes` are those that
    /// [`Self::new`] got.
    pub fn advance(
        &mut self,
        terrain: &mut RuntimeTerrain,
        meshes: &HashMap<String, AkmMesh>,
        patches: usize,
    ) {
        let patches = &self.patches[self.done..][..patches.min(self.pending())];
        let mut dark = vec![0; patches.len()];
        par_fill_cells(&mut dark, 1, |_, i| {
            let (x, y) = patches[i];
            terrain
                .get_patch_at(x, y)
                .map_or(0, |patch| patch_dark(terrain, patch, self, meshes))
        });
        for (&(x, y), dark) in patches.iter().zip(dark) {
            if let Some(patch) = terrain.patch_at_mut(x, y) {
                patch.dark = dark;
            }
        }
        self.done += patches.len();
    }
}

/// Occluders by the lane they stand in. The lanes run along the light, seen from above,
/// so that rays from a patch can only meet what is in its lane.
struct Lanes {
    occluders: Vec<Occluder>,
    /// Numbers of the occluders that rays from patches with their middle in the lane can reach.
    lanes: HashMap<i64, Vec<usize>>,
    /// Horizontal direction across the lanes, for a position in lanes.
    across: [f64; 2],
}

impl Lanes {
    fn new(occluders: Vec<Occluder>, dir: [f64; 3]) -> Self {
        let width = VISUAL_CELLS as f64;
        let length = dir[0].hypot(dir[1]).max(f64::MIN_POSITIVE) * width;
        let mut lanes = Self {
            occluders,
            lanes: HashMap::new(),
            across: [-dir[1] / length, dir[0] / length],
        };
        for (i, occluder) in lanes.occluders.iter().enumerate() {
            let [x0, x1, y0, y1, ..] = occluder.bbox;
            let corners = [[x0, y0], [x0, y1], [x1, y0], [x1, y1]].map(|at| lanes.position(at));
            let first = corners.into_iter().fold(f64::INFINITY, f64::min);
            let last = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
            // A corner of a patch is less than a lane away from its middle.
            for lane in (first - 1.0).floor() as i64..=(last + 1.0).floor() as i64 {
                lanes.lanes.entry(lane).or_default().push(i);
            }
        }
        lanes
    }

    fn position(&self, at: [f64; 2]) -> f64 {
        at[0] * self.across[0] + at[1] * self.across[1]
    }

    /// Occluders that rays from the patch with this middle may meet.
    fn at(&self, middle: [f64; 2]) -> impl Iterator<Item = &Occluder> {
        let lane = self.lanes.get(&(self.position(middle).floor() as i64));
        lane.into_iter().flatten().map(|&i| &self.occluders[i])
    }
}

/// What the light can meet, in the order in which C++ `HitWorld` asks it. That is only what is
/// in the tree: maps have items that are not.
fn collect_occluders(
    world: &RuntimeWorld,
    meshes: &HashMap<String, AkmMesh>,
    sprites: &HashMap<String, SpriteAtlas>,
    dir: [f64; 3],
) -> Vec<Occluder> {
    let instances = world.ids().into_iter().map(|id| &world.instances[id.0]);
    instances
        .filter(|instance| instance.is_visible() && instance.uses_tree())
        .filter_map(|instance| {
            let shape = match instance {
                RuntimeInstance::Mesh { mesh_id, tm, .. } => {
                    meshes.get(mesh_id)?;
                    let (name, tm) = (mesh_id.clone(), Box::new(*tm));
                    Shape::Mesh { name, tm }
                }
                RuntimeInstance::Sprite {
                    sprite_name,
                    pos,
                    yaw,
                    anim,
                    frame,
                    ..
                } => {
                    let atlas = sprites.get(sprite_name)?;
                    Shape::Sprite(SpriteOccluder::new(atlas, *pos, *yaw, *anim, *frame, dir))
                }
                RuntimeInstance::Item { .. } => Shape::Item,
            };
            Some(Occluder {
                bbox: *instance.bbox(),
                shape,
            })
        })
        .collect()
}

/// The triangles of a placed mesh whose bounds are needed, in world space with raw heights.
///
/// Whoever needs some bounds has to need all that contain them, too.
fn mesh_triangles(
    mesh: &AkmMesh,
    tm: &[f64; 16],
    is_needed: impl Fn(Bbox) -> bool,
) -> Vec<Triangle> {
    let place = |i: u32| {
        let v = &mesh.vertices[i as usize];
        let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
        std::array::from_fn(|i| tm[i] * x + tm[4 + i] * y + tm[8 + i] * z + tm[12 + i])
    };
    let groups = mesh.faces.chunks(FACES_PER_GROUP).zip(&mesh.groups);
    // Rounding keeps the order of numbers, so that no corner is outside of the box around these.
    let groups = groups.filter(|(_, group)| {
        let corner = |i: usize| [0, 1, 2].map(|axis| group.bounds[axis][i >> axis & 1].into());
        is_needed(transformed_bbox(tm, (0..8).map(corner)))
    });
    let triangles = groups.flat_map(|(faces, _)| faces.iter().map(|face| face.indices.map(place)));
    triangles
        .filter(|triangle| is_needed(bounds(triangle)))
        .collect()
}

/// A sprite as the light sees it: upright and facing the light.
struct SpriteOccluder {
    pos: [f64; 3],
    /// From the anchor to the right edge.
    half_width: [f64; 2],
    /// Lower and upper edge.
    z: [f64; 2],
    frame_size: [usize; 2],
    anchor_z: i32,
    cells: Vec<AnsiCell>,
}

impl SpriteOccluder {
    fn new(
        atlas: &SpriteAtlas,
        pos: [f32; 3],
        yaw: f32,
        anim: i32,
        frame: i32,
        dir: [f64; 3],
    ) -> Self {
        // C++ looks along the light, away from its source.
        let light_yaw = (-dir[1]).atan2(-dir[0]).to_degrees() - 90.0;
        let anim = atlas.anim_or_first(anim);
        let frame = frame.max(0) as usize % atlas.anims[anim];
        let turn = (yaw as f64 - light_yaw) * atlas.angles as f64 / 360.0;
        let angle = ((turn + 0.5).floor() as i32).rem_euclid(atlas.angles as i32);
        let bounds = atlas.bounds(pos);
        let half_width = (bounds[1] - bounds[0]) / 2.0;
        let (sin, cos) = light_yaw.to_radians().sin_cos();
        Self {
            pos: pos.map(f64::from),
            half_width: [half_width * cos, half_width * sin],
            z: [bounds[4], bounds[5]],
            frame_size: atlas.frame_size,
            anchor_z: atlas.anchors[0][2],
            cells: atlas.frame(anim, frame, angle as usize, false).to_vec(),
        }
    }

    /// Port of C++ `HitSprite`: where the line through `origin` crosses a cell of the sprite, in
    /// multiples of `dir`, and how high that cell stands.
    fn hit(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<(f64, f64)> {
        let facing = dir[0] * dir[0] + dir[1] * dir[1];
        if facing < 0.001 {
            return None;
        }
        let to_sprite = [self.pos[0] - origin[0], self.pos[1] - origin[1]];
        let t = (to_sprite[0] * dir[0] + to_sprite[1] * dir[1]) / facing;
        let across = [t * dir[0] - to_sprite[0], t * dir[1] - to_sprite[1]];
        let [half_x, half_y] = self.half_width;
        let squared = half_x * half_x + half_y * half_y;
        let x = (across[0] * half_x + across[1] * half_y + squared) / (2.0 * squared);
        let y = (origin[2] + t * dir[2] - self.z[0]) / (self.z[1] - self.z[0]);
        if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
            return None;
        }
        let [width, height] = self.frame_size;
        let [column, row] = [(x * width as f64) as usize, (y * height as f64) as usize];
        let cell = self.cells[column + row * width];
        let has_background = cell.bk != SPRITE_TRANSPARENT_INDEX && cell.gl != 219;
        let has_ink = cell.fg != SPRITE_TRANSPARENT_INDEX && cell.gl != 0 && cell.gl != b' ';
        let cells_up = (2.0 * cell.spare as f64 + self.anchor_z as f64) * 0.5;
        let top = HEIGHT_SCALE as f64 / 4.0 + self.pos[2] + cells_up * SPRITE_CELL_HEIGHT as f64;
        (has_background || has_ink).then_some((t, top))
    }
}

fn patch_dark(
    terrain: &RuntimeTerrain,
    patch: &RuntimePatch,
    pass: &ShadowPass,
    meshes: &HashMap<String, AkmMesh>,
) -> u64 {
    let ShadowPass { occluders, dir, .. } = pass;
    let dir = *dir;
    let inv_dir = dir.map(|d| 1.0 / d);

    // Skip what no ray from this patch can reach. A ray may start anywhere in the patch,
    // which is the same as growing the obstacle by the patch's size. Cell centers can lie
    // outside the patch's height range, but by less than its size.
    let size = VISUAL_CELLS as f64;
    let (lo, hi) = (patch.lo as f64, patch.hi as f64);
    let corner = [patch.x as f64 * size, patch.y as f64 * size, lo - (hi - lo)];
    let is_reached = |[x0, x1, y0, y1, z0, z1]: Bbox, min_rise: f64| {
        let grown = [x0 - size, x1, y0 - size, y1, z0 - 3.0 * (hi - lo), z1];
        z1 > corner[2] + min_rise
            && ray_intersects_bbox(&grown, corner, inv_dir, f64::INFINITY).is_some()
    };

    let mut ground = Vec::new();
    terrain.visit_where(&|bbox| is_reached(bbox, TERRAIN_TOLERANCE), &mut |patch| {
        let triangles = patch_triangles(patch);
        ground.extend(triangles.filter(|t| is_reached(bounds(t), TERRAIN_TOLERANCE)));
    });
    let middle = [corner[0] + size / 2.0, corner[1] + size / 2.0];
    let is_on_line = |[x0, x1, y0, y1, z0, z1]: Bbox| {
        let grown = [x0 - size, x1, y0 - size, y1, z0 - 3.0 * (hi - lo), z1];
        line_through_box(&grown, corner, dir).is_some()
    };
    let near: Vec<_> = occluders
        .at(middle)
        .filter(|occluder| is_on_line(occluder.bbox))
        .collect();
    // Among meshes only, the order does not matter, and one above the ground is enough.
    let has_only_meshes = near.iter().all(|o| matches!(o.shape, Shape::Mesh { .. }));
    let is_needed = |bounds: Bbox| match has_only_meshes {
        true => is_reached(bounds, 0.0),
        false => is_on_line(bounds),
    };
    let near = near.into_iter().map(|occluder| {
        let triangles = match &occluder.shape {
            Shape::Mesh { name, tm } => {
                let mesh = meshes.get(name);
                mesh.map_or_else(Vec::new, |mesh| mesh_triangles(mesh, tm, is_needed))
            }
            _ => Vec::new(),
        };
        (occluder, triangles)
    });
    let near: Vec<_> = near.collect();

    let mut dark = 0;
    for v in 0..VISUAL_CELLS {
        for u in 0..VISUAL_CELLS {
            let center = patch.sample_cell_center(u, v);
            if blocks(ground.iter(), center, dir, TERRAIN_TOLERANCE)
                || if has_only_meshes {
                    let triangles = near.iter().flat_map(|(_, triangles)| triangles);
                    blocks(triangles, center, dir, 0.0)
                } else {
                    is_in_shadow(&near, center, dir)
                }
            {
                dark |= 1u64 << (u + v * VISUAL_CELLS);
            }
        }
    }
    dark
}

/// Whether C++ `HitWorld`, looking down along the light, ends above `origin`.
///
/// Each hit counts only if it is nearer to the light than the one before, but C++ does not ask
/// that of an item: below a roof, an item further down brings the light back.
fn is_in_shadow(occluders: &[(&Occluder, Vec<Triangle>)], origin: [f64; 3], dir: [f64; 3]) -> bool {
    let mut nearest = f64::NEG_INFINITY;
    let mut height = origin[2];
    for (occluder, triangles) in occluders {
        let Some([_, top]) = line_through_box(&occluder.bbox, origin, dir) else {
            continue;
        };
        match &occluder.shape {
            Shape::Mesh { .. } => {
                for t in triangles.iter().filter_map(|t| line_hit(origin, dir, t)) {
                    if t >= nearest {
                        (nearest, height) = (t, origin[2] + t * dir[2]);
                    }
                }
            }
            Shape::Sprite(sprite) => {
                if let Some((t, cell_height)) = sprite.hit(origin, dir)
                    && t >= nearest
                    && cell_height > height
                {
                    (nearest, height) = (t, cell_height);
                }
            }
            Shape::Item => (nearest, height) = (top, origin[2] + top * dir[2]),
        }
    }
    height > origin[2]
}

/// Where the line through `origin` enters and leaves the box, in multiples of `dir`. Like in C++,
/// a line along a side of the box is inside.
fn line_through_box(bbox: &Bbox, origin: [f64; 3], dir: [f64; 3]) -> Option<[f64; 2]> {
    let mut inside = [f64::NEG_INFINITY, f64::INFINITY];
    for axis in 0..3 {
        let sides = [0, 1].map(|side| bbox[2 * axis + side] - origin[axis]);
        if dir[axis].abs() < 1e-9 {
            if sides[0] > 0.0 || sides[1] < 0.0 {
                return None;
            }
            continue;
        }
        let [a, b] = sides.map(|side| side / dir[axis]);
        inside = [inside[0].max(a.min(b)), inside[1].min(a.max(b))];
    }
    (inside[0] <= inside[1]).then_some(inside)
}

fn bounds(triangle: &Triangle) -> Bbox {
    let [a, b, c] = triangle;
    let low = |axis: usize| a[axis].min(b[axis]).min(c[axis]);
    let high = |axis: usize| a[axis].max(b[axis]).max(c[axis]);
    [low(0), high(0), low(1), high(1), low(2), high(2)]
}

/// The 32 triangles the patch is drawn with, with raw heights.
pub(crate) fn patch_triangles(patch: &RuntimePatch) -> impl Iterator<Item = Triangle> + '_ {
    let step = (VISUAL_CELLS / HEIGHT_CELLS) as f64;
    let origin = [patch.x, patch.y].map(|v| (v * VISUAL_CELLS as i32) as f64);
    (0..HEIGHT_CELLS * HEIGHT_CELLS).flat_map(move |cell| {
        let (hx, hy) = (cell % HEIGHT_CELLS, cell / HEIGHT_CELLS);
        let v: [[f64; 3]; 4] = std::array::from_fn(|i| {
            let (x, y) = (hx + i % 2, hy + i / 2);
            [
                origin[0] + x as f64 * step,
                origin[1] + y as f64 * step,
                patch.height[y][x] as f64,
            ]
        });
        if patch.diag & (1 << cell) != 0 {
            [[v[2], v[0], v[1]], [v[2], v[1], v[3]]]
        } else {
            [[v[0], v[3], v[2]], [v[0], v[1], v[3]]]
        }
    })
}

/// Whether the ray passes through one of the triangles more than `min_rise` above its origin.
fn blocks<'a>(
    mut triangles: impl Iterator<Item = &'a Triangle>,
    origin: [f64; 3],
    dir: [f64; 3],
    min_rise: f64,
) -> bool {
    triangles.any(|triangle| line_hit(origin, dir, triangle).is_some_and(|t| dir[2] * t > min_rise))
}

/// Where the line through `origin` crosses the triangle, in multiples of `dir`.
///
/// C++ `RayIntersectsTriangle` (matrix.h): two-sided, edges included.
pub(crate) fn line_hit(origin: [f64; 3], dir: [f64; 3], [v0, v1, v2]: &Triangle) -> Option<f64> {
    let sub = |a: &[f64; 3], b: &[f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let (edge1, edge2) = (sub(v1, v0), sub(v2, v0));
    let h = cross(dir, edge2);
    let a = dot(edge1, h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = sub(&origin, v0);
    let u = f * dot(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, edge1);
    let v = f * dot(dir, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    Some(f * dot(edge2, q))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_terrain::{A3dTerrain, TerrainPatch};
    use crate::asset_loader::a3d_world::{A3dWorld, DEFAULT_MATERIAL_KEY, ItemId, WorldInstance};
    use crate::asset_loader::akm_mesh::parse_akm;
    use crate::asset_loader::constants::HEIGHT_CELLS_PLUS_ONE;
    use crate::world::instance::{INST_USE_TREE, INST_VISIBLE};

    fn flat(x: i32, y: i32, height: u16) -> TerrainPatch {
        TerrainPatch {
            x,
            y,
            height: [[height; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: [[1u16; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        }
    }

    /// The dark bits of each patch, without any meshes.
    fn terrain_dark(patches: Vec<TerrainPatch>) -> impl Fn(i32, i32) -> u64 {
        let mut terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain { patches });
        let world = RuntimeWorld::default();
        update_terrain_dark(
            &mut terrain,
            &world,
            &HashMap::new(),
            &HashMap::new(),
            LIGHT_DIR,
            || {},
        );
        move |x, y| terrain.get_patch_at(x, y).expect("patch").dark
    }

    /// Bits of the visual columns `columns` in all rows.
    fn columns(columns: std::ops::Range<usize>) -> u64 {
        let row: u64 = columns.map(|u| 1 << u).sum();
        (0..VISUAL_CELLS).map(|v| row << (v * VISUAL_CELLS)).sum()
    }

    #[test]
    fn flat_terrain_has_no_shadows() {
        let dark = terrain_dark(vec![flat(0, 0, 100), flat(1, 0, 100)]);
        assert_eq!((dark(0, 0), dark(1, 0)), (0, 0));
    }

    #[test]
    fn a_ridge_shades_the_ground_behind_it() {
        // The light comes from +x at 45 degrees. A ridge 64 raw (4 world) units high
        // at x = 14 shades 4 units on its -x side.
        let mut ridge = flat(1, 0, 0);
        for row in &mut ridge.height {
            row[3] = 64;
        }
        let dark = terrain_dark(vec![flat(0, 0, 0), ridge, flat(2, 0, 0)]);
        assert_eq!(dark(0, 0), 0, "too far away");
        assert_eq!(dark(1, 0) & columns(0..2), 0);
        assert_eq!(dark(1, 0) & columns(2..4), columns(2..4));
        assert_eq!(dark(2, 0), 0, "facing the light");
    }

    #[test]
    fn stored_shadows_come_back_only_to_their_own_map() {
        let map = |last: i32| {
            let patches = vec![flat(0, 0, 0), flat(-3, 2, 0), flat(last, 0, 900)];
            RuntimeTerrain::build_from_parsed(&A3dTerrain { patches })
        };
        let mut terrain = map(7);
        let none = HashMap::new();
        let world = RuntimeWorld::default();
        update_terrain_dark(
            &mut terrain,
            &world,
            &none,
            &HashMap::new(),
            LIGHT_DIR,
            || {},
        );
        let shadows = stored(&terrain);
        assert!(
            shadows[4..].iter().any(|&byte| byte != 0),
            "no shadow at all"
        );

        let mut same = map(7);
        let pass = ShadowPass::restore(&mut same, &shadows).expect("the same map");
        assert_eq!(pass.pending(), 0);
        assert_eq!(stored(&same), shadows);
        assert!(ShadowPass::restore(&mut map(8), &shadows).is_none());
        assert!(ShadowPass::restore(&mut same, &shadows[..20]).is_none());
        assert!(ShadowPass::restore(&mut same, &[]).is_none());
    }

    #[test]
    fn shadows_reach_across_missing_patches() {
        let mut ridge = flat(3, 0, 0);
        for row in &mut ridge.height {
            row[1] = 1600;
        }
        let dark = terrain_dark(vec![flat(0, 0, 0), ridge]);
        assert_eq!(dark(0, 0), u64::MAX);
    }

    #[test]
    fn meshes_cast_shadows() {
        // An upright wall at x = 5, 3 units (48 raw) high, spanning the patch.
        let wall = parse_akm(
            "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\n\
             property float z\nelement face 1\nproperty list uchar uint vertex_indices\n\
             end_header\n5 0 0\n5 8 0\n5 8 48\n5 0 48\n4 0 1 2 3\n",
        )
        .unwrap();
        let meshes = HashMap::from([("wall.akm".to_string(), wall)]);
        let dark = |flags| {
            let mut tm = [0.0; 16];
            for i in 0..4 {
                tm[i * 5] = 1.0;
            }
            let mut world = RuntimeWorld::build_from_parsed(&A3dWorld {
                format_version: 1,
                instances: vec![WorldInstance::Mesh {
                    mesh_id: "wall.akm".into(),
                    inst_name: String::new(),
                    tm,
                    flags,
                    story_id: -1,
                    material_key: DEFAULT_MATERIAL_KEY,
                    uid: 0,
                }],
            });
            world.fit_mesh_bounds(&meshes);
            let mut terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
                patches: vec![flat(0, 0, 0)],
            });
            update_terrain_dark(
                &mut terrain,
                &world,
                &meshes,
                &HashMap::new(),
                LIGHT_DIR,
                || {},
            );
            terrain.get_patch_at(0, 0).unwrap().dark
        };
        assert_eq!(dark(INST_VISIBLE | INST_USE_TREE), columns(2..5));
        assert_eq!(dark(INST_USE_TREE), 0, "hidden instances cast no shadow");
    }

    #[test]
    fn only_what_no_ray_can_reach_is_skipped() {
        let choice = crate::maps::MapChoice::default();
        let map = crate::maps::load::load_map(&choice, &Default::default()).expect("map");
        let occluders =
            collect_occluders(&map.world, &map.meshes.loaded, &HashMap::new(), LIGHT_DIR);
        let triangles: Vec<_> = occluders
            .into_iter()
            .flat_map(|occluder| match occluder.shape {
                Shape::Mesh { name, tm } => {
                    mesh_triangles(&map.meshes.loaded[&name], &tm, |_| true)
                }
                _ => Vec::new(),
            })
            .collect();
        let mut ground = Vec::new();
        map.terrain
            .for_each_patch(|patch| ground.extend(patch_triangles(patch)));
        // The light shines along x.
        let in_row = |t: &Triangle, row: f64| bounds(t)[2] < row + 8.0 && bounds(t)[3] > row;
        let dir = [LIGHT_DIR[0], 0.0, LIGHT_DIR[2] * HEIGHT_SCALE as f64];
        for row in [-9, 0, 1, 2, 5] {
            let origin = (row * VISUAL_CELLS as i32) as f64;
            let meshes: Vec<_> = triangles.iter().filter(|t| in_row(t, origin)).collect();
            let ground: Vec<_> = ground.iter().filter(|t| in_row(t, origin)).collect();
            for column in -10..20 {
                let Some(patch) = map.terrain.get_patch_at(column, row) else {
                    continue;
                };
                for i in 0..VISUAL_CELLS * VISUAL_CELLS {
                    let center = patch.sample_cell_center(i % VISUAL_CELLS, i / VISUAL_CELLS);
                    let dark = blocks(ground.iter().copied(), center, dir, TERRAIN_TOLERANCE)
                        || blocks(meshes.iter().copied(), center, dir, 0.0);
                    // Sprites and items shade cells too.
                    assert!(
                        !dark || patch.dark >> i & 1 == 1,
                        "({column}, {row}) cell {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn items_cast_shadows() {
        let item = |flags| WorldInstance::Item {
            item: ItemId::Old(1),
            count: 1,
            pos: [4.0, 4.2, 40.0],
            yaw: 0.0,
            flags,
            story_id: -1,
        };
        let dark = |flags| {
            let world = RuntimeWorld::build_from_parsed(&A3dWorld {
                format_version: 1,
                instances: vec![item(flags)],
            });
            let mut terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
                patches: vec![flat(0, 0, 0)],
            });
            let (meshes, sprites) = (HashMap::new(), HashMap::new());
            update_terrain_dark(&mut terrain, &world, &meshes, &sprites, LIGHT_DIR, || {});
            terrain.get_patch_at(0, 0).unwrap().dark
        };
        // From x = 1.5 to 6.5 and 2.5 to 2.66 units up, so 2.5 units towards -x.
        let shaded = (2..7).map(|v| 0b1111 << (v * VISUAL_CELLS)).sum::<u64>();
        assert_eq!(dark(INST_VISIBLE | INST_USE_TREE), shaded);
        assert_eq!(dark(INST_USE_TREE), 0);
        assert_eq!(dark(INST_VISIBLE), 0, "the light does not find it");
    }

    #[test]
    fn a_line_along_a_side_of_a_box_is_inside() {
        let bbox = [0.0, 1.0, 2.0, 3.0, 0.0, 16.0];
        let line = |y| line_through_box(&bbox, [0.0, y, 0.0], [1.0, 0.0, 16.0]);
        assert_eq!(line(2.0), Some([0.0, 1.0]));
        assert_eq!(line(3.0), Some([0.0, 1.0]));
        assert_eq!(line(3.01), None);
    }

    #[test]
    fn an_item_further_down_brings_the_light_back() {
        let dir = [1.0, 0.0, 16.0];
        let roof = [
            [-50.0, -50.0, 100.0],
            [50.0, -50.0, 100.0],
            [0.0, 50.0, 100.0],
        ];
        let mesh = Occluder {
            bbox: bounds(&roof),
            shape: Shape::Mesh {
                name: "roof.akm".into(),
                tm: Box::new([0.0; 16]),
            },
        };
        let item = |bbox| Occluder {
            bbox,
            shape: Shape::Item,
        };
        let below = item([-9.0, 0.0, -1.0, 1.0, -80.0, -40.0]);
        let above = item([-9.0, 9.0, -1.0, 1.0, 40.0, 80.0]);
        let is_dark = |order: &[&Occluder]| {
            let near: Vec<_> = order
                .iter()
                .map(|occluder| match &occluder.shape {
                    Shape::Mesh { .. } => (*occluder, vec![roof]),
                    _ => (*occluder, Vec::new()),
                })
                .collect();
            is_in_shadow(&near, [0.0; 3], dir)
        };
        assert!(is_dark(&[&mesh]));
        assert!(!is_dark(&[&below]));
        assert!(is_dark(&[&below, &mesh]));
        assert!(!is_dark(&[&mesh, &below]));
        assert!(is_dark(&[&mesh, &below, &above]));
    }
}
