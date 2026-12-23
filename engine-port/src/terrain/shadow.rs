//! Static terrain shadows.
//!
//! Port of the C++ `DarkUpdater` (terrain.cpp). Every visual cell gets a bit that
//! tells whether terrain, a mesh, a sprite or an item stands between its center and the light. The
//! light never moves, so this runs when a map or its meshes are loaded, not per frame.

use std::collections::HashMap;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::SPRITE_TRANSPARENT_INDEX;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::render::parallel::par_fill_cells;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::sprite_blit::SPRITE_CELL_HEIGHT;
use crate::render::types::AnsiCell;
use crate::world::RuntimeWorld;
use crate::world::bsp::ray_intersects_bbox;
use crate::world::instance::{Bbox, RuntimeInstance};

use super::RuntimeTerrain;
use super::patch_runtime::RuntimePatch;

/// Direction toward the light, in world units. Same light as `GameCamera::light_dir`.
pub const LIGHT_DIR: [f64; 3] = [1.0, 0.0, 1.0];

/// Terrain has to rise this far above a cell to shade it (C++ `HEIGHT_SCALE/4`).
const TERRAIN_TOLERANCE: f64 = HEIGHT_SCALE as f64 / 4.0;

type Triangle = [[f64; 3]; 3];

/// A mesh instance in world space, with raw heights.
struct Occluder {
    bbox: Bbox,
    triangles: Vec<Triangle>,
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
        pass.advance(terrain, PATCHES_PER_STEP);
        on_step();
    }
    pass.apply(terrain);
}

/// The shadows of a map, computed in steps.
pub struct ShadowPass {
    occluders: Lanes,
    sprites: Vec<SpriteOccluder>,
    items: Vec<Bbox>,
    dir: [f64; 3],
    patches: Vec<(i32, i32)>,
    /// Of the first patches.
    dark: Vec<u64>,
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
        let items = world.instances.iter().filter(|inst| inst.is_visible());
        let items = items.filter(|inst| inst.is_item());
        let mut patches = Vec::new();
        terrain.for_each_patch(|patch| patches.push((patch.x, patch.y)));
        Self {
            occluders: Lanes::new(collect_occluders(world, meshes), dir),
            sprites: collect_sprites(world, sprites, dir),
            items: items.map(|inst| *inst.bbox()).collect(),
            dir,
            dark: Vec::with_capacity(patches.len()),
            patches,
        }
    }

    /// How many patches are not done.
    pub fn pending(&self) -> usize {
        self.patches.len() - self.dark.len()
    }

    /// Do the next patches, on all processors.
    pub fn advance(&mut self, terrain: &RuntimeTerrain, patches: usize) {
        let done = self.dark.len();
        let patches = &self.patches[done..][..patches.min(self.pending())];
        let mut dark = vec![0; patches.len()];
        par_fill_cells(&mut dark, 1, |_, i| {
            let (x, y) = patches[i];
            terrain
                .get_patch_at(x, y)
                .map_or(0, |patch| patch_dark(terrain, patch, self))
        });
        self.dark.extend(dark);
    }

    /// Put the shadows that are done on the terrain.
    pub fn apply(&self, terrain: &mut RuntimeTerrain) {
        let mut dark = self.dark.iter();
        terrain.for_each_patch_mut(|patch| patch.dark = *dark.next().unwrap_or(&0));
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

fn collect_occluders(world: &RuntimeWorld, meshes: &HashMap<String, AkmMesh>) -> Vec<Occluder> {
    let visible = world.instances.iter().filter(|inst| inst.is_visible());
    visible
        .filter_map(|instance| {
            let RuntimeInstance::Mesh {
                mesh_id, tm, bbox, ..
            } = instance
            else {
                return None;
            };
            let mesh = meshes.get(mesh_id)?;
            let vertices: Vec<[f64; 3]> = mesh
                .vertices
                .iter()
                .map(|v| {
                    let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
                    std::array::from_fn(|i| tm[i] * x + tm[4 + i] * y + tm[8 + i] * z + tm[12 + i])
                })
                .collect();
            let faces = mesh.faces.iter();
            Some(Occluder {
                bbox: *bbox,
                triangles: faces
                    .map(|face| face.indices.map(|i| vertices[i as usize]))
                    .collect(),
            })
        })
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

fn collect_sprites(
    world: &RuntimeWorld,
    sprites: &HashMap<String, SpriteAtlas>,
    dir: [f64; 3],
) -> Vec<SpriteOccluder> {
    // C++ looks along the light, away from its source.
    let light_yaw = (-dir[1]).atan2(-dir[0]).to_degrees() - 90.0;
    let visible = world.instances.iter().filter(|inst| inst.is_visible());
    visible
        .filter_map(|instance| {
            let RuntimeInstance::Sprite {
                sprite_name,
                pos,
                yaw,
                anim,
                frame,
                ..
            } = instance
            else {
                return None;
            };
            let atlas = sprites.get(sprite_name)?;
            let anim = atlas.anim_or_first(*anim);
            let frame = (*frame).max(0) as usize % atlas.anims[anim];
            let turn = (*yaw as f64 - light_yaw) * atlas.angles as f64 / 360.0;
            let angle = ((turn + 0.5).floor() as i32).rem_euclid(atlas.angles as i32);
            let bounds = atlas.bounds(*pos);
            let half_width = (bounds[1] - bounds[0]) / 2.0;
            let (sin, cos) = light_yaw.to_radians().sin_cos();
            Some(SpriteOccluder {
                pos: pos.map(f64::from),
                half_width: [half_width * cos, half_width * sin],
                z: [bounds[4], bounds[5]],
                frame_size: atlas.frame_size,
                anchor_z: atlas.anchors[0][2],
                cells: atlas.frame(anim, frame, angle as usize, false).to_vec(),
            })
        })
        .collect()
}

impl SpriteOccluder {
    /// Whether lines along `dir` that pass `point` within `distance` can meet the
    /// sprite, seen from above.
    fn is_near_line(&self, point: [f64; 2], dir: [f64; 3], distance: f64) -> bool {
        let to_sprite = [self.pos[0] - point[0], self.pos[1] - point[1]];
        let offset = to_sprite[0] * dir[1] - to_sprite[1] * dir[0];
        let reach = distance + self.half_width[0].hypot(self.half_width[1]);
        offset.abs() <= reach * dir[0].hypot(dir[1])
    }

    /// Port of C++ `HitSprite` as the shadow pass uses it: the line through `origin`
    /// has to cross a cell that stands above `origin`, on either side of it.
    fn blocks(&self, origin: [f64; 3], dir: [f64; 3]) -> bool {
        let facing = dir[0] * dir[0] + dir[1] * dir[1];
        if facing < 0.001 {
            return false;
        }
        let to_sprite = [self.pos[0] - origin[0], self.pos[1] - origin[1]];
        let t = (to_sprite[0] * dir[0] + to_sprite[1] * dir[1]) / facing;
        let across = [t * dir[0] - to_sprite[0], t * dir[1] - to_sprite[1]];
        let [half_x, half_y] = self.half_width;
        let squared = half_x * half_x + half_y * half_y;
        let x = (across[0] * half_x + across[1] * half_y + squared) / (2.0 * squared);
        let y = (origin[2] + t * dir[2] - self.z[0]) / (self.z[1] - self.z[0]);
        if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
            return false;
        }
        let [width, height] = self.frame_size;
        let [column, row] = [(x * width as f64) as usize, (y * height as f64) as usize];
        let cell = self.cells[column + row * width];
        let has_background = cell.bk != SPRITE_TRANSPARENT_INDEX && cell.gl != 219;
        let has_ink = cell.fg != SPRITE_TRANSPARENT_INDEX && cell.gl != 0 && cell.gl != b' ';
        let cells_up = (2.0 * cell.spare as f64 + self.anchor_z as f64) * 0.5;
        let top = HEIGHT_SCALE as f64 / 4.0 + self.pos[2] + cells_up * SPRITE_CELL_HEIGHT as f64;
        (has_background || has_ink) && top > origin[2]
    }
}

fn patch_dark(terrain: &RuntimeTerrain, patch: &RuntimePatch, pass: &ShadowPass) -> u64 {
    let ShadowPass {
        occluders,
        sprites,
        items,
        dir,
        ..
    } = pass;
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
    let meshes: Vec<_> = occluders
        .at(middle)
        .filter(|occluder| is_reached(occluder.bbox, 0.0))
        .flat_map(|occluder| &occluder.triangles)
        .filter(|triangle| is_reached(bounds(triangle), 0.0))
        .collect();
    let nearby_sprites: Vec<_> = sprites
        .iter()
        .filter(|sprite| sprite.is_near_line(middle, dir, size))
        .collect();
    let nearby_items: Vec<_> = items
        .iter()
        .filter(|item| is_reached(**item, 0.0))
        .collect();

    let mut dark = 0;
    for v in 0..VISUAL_CELLS {
        for u in 0..VISUAL_CELLS {
            let center = patch.sample_cell_center(u, v);
            if blocks(ground.iter(), center, dir, TERRAIN_TOLERANCE)
                || blocks(meshes.iter().copied(), center, dir, 0.0)
                || nearby_sprites
                    .iter()
                    .any(|sprite| sprite.blocks(center, dir))
                // C++ `ItemInst::Hit`: items are boxes for the light.
                || nearby_items.iter().any(|item| {
                    ray_intersects_bbox(item, center, inv_dir, f64::INFINITY).is_some()
                })
            {
                dark |= 1u64 << (u + v * VISUAL_CELLS);
            }
        }
    }
    dark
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
    use crate::world::instance::INST_VISIBLE;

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
        assert_eq!(dark(INST_VISIBLE), columns(2..5));
        assert_eq!(dark(0), 0, "hidden instances cast no shadow");
    }

    #[test]
    fn only_what_no_ray_can_reach_is_skipped() {
        let choice = crate::maps::MapChoice::default();
        let map = crate::maps::load::load_map(&choice, &Default::default()).expect("map");
        let occluders = collect_occluders(&map.world, &map.meshes.loaded);
        let triangles: Vec<_> = occluders.into_iter().flat_map(|o| o.triangles).collect();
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
        assert_eq!(dark(INST_VISIBLE), shaded);
        assert_eq!(dark(0), 0);
    }
}
