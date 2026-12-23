//! Static terrain shadows.
//!
//! Port of the C++ `DarkUpdater` (terrain.cpp). Every visual cell gets a bit that
//! tells whether terrain or a mesh stands between its center and the light. The
//! light never moves, so this runs when a map or its meshes are loaded, not per frame.

use std::collections::HashMap;

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::render::parallel::par_fill_cells;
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

/// Recompute the `dark` bits of every patch.
///
/// `light_dir` points toward the light and must point up. Meshes missing from
/// `meshes` cast no shadow.
pub fn update_terrain_dark(
    terrain: &mut RuntimeTerrain,
    world: &RuntimeWorld,
    meshes: &HashMap<String, AkmMesh>,
    light_dir: [f64; 3],
) {
    assert!(light_dir[2] > 0.0, "the light must be above the terrain");
    let dir = [
        light_dir[0],
        light_dir[1],
        light_dir[2] * HEIGHT_SCALE as f64,
    ];
    let occluders = collect_occluders(world, meshes);

    let mut patches = Vec::new();
    let mut top = 0;
    terrain.for_each_patch(|patch| {
        top = top.max(patch.hi);
        patches.push((patch.x, patch.y));
    });
    let mut dark = vec![0u64; patches.len()];
    let shared = &*terrain;
    par_fill_cells(&mut dark, 1, |_, i| {
        let (x, y) = patches[i];
        shared.get_patch_at(x, y).map_or(0, |patch| {
            patch_dark(shared, patch, &occluders, dir, top as f64)
        })
    });

    let mut dark = dark.into_iter();
    terrain.for_each_patch_mut(|patch| patch.dark = dark.next().unwrap_or(0));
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

fn patch_dark(
    terrain: &RuntimeTerrain,
    patch: &RuntimePatch,
    occluders: &[Occluder],
    dir: [f64; 3],
    top: f64,
) -> u64 {
    let inv_dir = dir.map(|d| 1.0 / d);

    // Skip occluders that no ray from this patch can reach. A ray may start anywhere
    // in the patch, which is the same as growing the occluder by the patch's size.
    // Cell centers can lie outside the patch's height range, but by less than its size.
    let size = VISUAL_CELLS as f64;
    let (lo, hi) = (patch.lo as f64, patch.hi as f64);
    let corner = [patch.x as f64 * size, patch.y as f64 * size, lo - (hi - lo)];
    let nearby: Vec<&Occluder> = occluders
        .iter()
        .filter(|occluder| {
            let mut bbox = occluder.bbox;
            bbox[0] -= size;
            bbox[2] -= size;
            bbox[4] -= 3.0 * (hi - lo);
            ray_intersects_bbox(&bbox, corner, inv_dir, f64::INFINITY).is_some()
        })
        .collect();

    let mut dark = 0;
    for v in 0..VISUAL_CELLS {
        for u in 0..VISUAL_CELLS {
            let center = patch.sample_cell_center(u, v);
            if terrain_blocks(terrain, center, dir, top)
                || nearby.iter().any(|occluder| {
                    ray_intersects_bbox(&occluder.bbox, center, inv_dir, f64::INFINITY).is_some()
                        && blocks(occluder.triangles.iter().copied(), center, dir, 0.0)
                })
            {
                dark |= 1u64 << (u + v * VISUAL_CELLS);
            }
        }
    }
    dark
}

/// Follow a ray from patch to patch until it is above all terrain.
fn terrain_blocks(terrain: &RuntimeTerrain, origin: [f64; 3], dir: [f64; 3], top: f64) -> bool {
    let size = VISUAL_CELLS as f64;
    let mut patch_pos = [origin[0], origin[1]].map(|v| (v / size).floor() as i32);
    let mut entry = 0.0;
    while origin[2] + dir[2] * entry <= top {
        if let Some(patch) = terrain.get_patch_at(patch_pos[0], patch_pos[1])
            && origin[2] + dir[2] * entry <= patch.hi as f64
            && blocks(patch_triangles(patch), origin, dir, TERRAIN_TOLERANCE)
        {
            return true;
        }
        // Leave through whichever side comes first.
        let exits: [f64; 2] = std::array::from_fn(|axis| {
            let side = patch_pos[axis] + i32::from(dir[axis] > 0.0);
            match dir[axis] {
                0.0 => f64::INFINITY,
                d => (side as f64 * size - origin[axis]) / d,
            }
        });
        let axis = usize::from(exits[1] < exits[0]);
        if exits[axis].is_infinite() {
            return false; // straight up
        }
        entry = exits[axis];
        patch_pos[axis] += if dir[axis] > 0.0 { 1 } else { -1 };
    }
    false
}

/// The 32 triangles the patch is drawn with, with raw heights.
fn patch_triangles(patch: &RuntimePatch) -> impl Iterator<Item = Triangle> + '_ {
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
fn blocks(
    mut triangles: impl Iterator<Item = Triangle>,
    origin: [f64; 3],
    dir: [f64; 3],
    min_rise: f64,
) -> bool {
    triangles
        .any(|triangle| line_hit(origin, dir, &triangle).is_some_and(|t| dir[2] * t > min_rise))
}

/// Where the line through `origin` crosses the triangle, in multiples of `dir`.
///
/// C++ `RayIntersectsTriangle` (matrix.h): two-sided, edges included.
fn line_hit(origin: [f64; 3], dir: [f64; 3], [v0, v1, v2]: &Triangle) -> Option<f64> {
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
    use crate::asset_loader::a3d_world::WorldInstance;
    use crate::asset_loader::akm_mesh::parse_akm;
    use crate::asset_loader::constants::HEIGHT_CELLS_PLUS_ONE;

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
        update_terrain_dark(&mut terrain, &world, &HashMap::new(), LIGHT_DIR);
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
            let mut tm = vec![0.0; 16];
            for i in 0..4 {
                tm[i * 5] = 1.0;
            }
            let mut world = RuntimeWorld::build_from_parsed(
                &crate::asset_loader::a3d_world::A3dWorld {
                    format_version: 1,
                    instances: vec![WorldInstance::Mesh {
                        mesh_id: "wall.akm".into(),
                        inst_name: String::new(),
                        tm,
                        flags,
                        story_id: -1,
                    }],
                },
                None,
            );
            world.fit_mesh_bounds(&meshes);
            let mut terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain {
                patches: vec![flat(0, 0, 0)],
            });
            update_terrain_dark(&mut terrain, &world, &meshes, LIGHT_DIR);
            terrain.get_patch_at(0, 0).unwrap().dark
        };
        use crate::world::instance::INST_VISIBLE;
        assert_eq!(dark(INST_VISIBLE), columns(2..5));
        assert_eq!(dark(0), 0, "hidden instances cast no shadow");
    }
}
