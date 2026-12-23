//! Collects the terrain and mesh triangles around a character.

use crate::asset_loader::akm_mesh::AkmMesh;
use crate::asset_loader::constants::{HEIGHT_CELLS, VISUAL_CELLS};
use crate::audio::Surface;
use crate::render::assembly::MeshRegistry;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;
use crate::world::instance::RuntimeInstance;

use super::soup::Soup;

/// Vertices with more alpha than this belong to leaves, which do not block the way.
const LEAF_ALPHA: u8 = 128;

/// A rectangle in world units, seen from above, as planes that face inwards.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub planes: [[f64; 4]; 4],
}

impl Area {
    /// The surroundings of a character with `radius` that moves from `pos` by `motion`.
    pub fn around_path(pos: [f32; 2], motion: [f32; 2], radius: f32) -> Self {
        let [x, y] = [0, 1].map(|i| pos[i] as f64 + motion[i] as f64 * 0.5);
        let [reach_x, reach_y] = motion.map(|m| m.abs() as f64 * 0.5 + radius as f64 + 0.1);
        Self {
            planes: [
                [1.0, 0.0, 0.0, reach_x - x],
                [-1.0, 0.0, 0.0, reach_x + x],
                [0.0, 1.0, 0.0, reach_y - y],
                [0.0, -1.0, 0.0, reach_y + y],
            ],
        }
    }
}

/// Compute triangle normal from three vertices. Returns `[nx, ny, nz, w]`
/// where the plane equation is `nx*x + ny*y + nz*z + w = 0`.
pub fn compute_plane(v0: &[f32; 3], v1: &[f32; 3], v2: &[f32; 3]) -> [f32; 4] {
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];

    let nx = e1[1] * e2[2] - e1[2] * e2[1];
    let ny = e1[2] * e2[0] - e1[0] * e2[2];
    let nz = e1[0] * e2[1] - e1[1] * e2[0];

    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    if len < 1e-12 {
        return [0.0, 0.0, 1.0, 0.0]; // Degenerate triangle fallback
    }

    // Rounded as in C++: whether a character that slides along a surface touches it again
    // depends on the last bit.
    let scale = 1.0 / len;
    let [nx, ny, nz] = [nx, ny, nz].map(|n| n * scale);
    let w = -(nx * v0[0] + ny * v0[1] + nz * v0[2]);

    [nx, ny, nz, w]
}

/// Collect the triangles of all terrain patches that touch `area`.
///
/// Where a character touches several triangles at once the first one counts, so the
/// order is that of C++.
pub fn collect_terrain_triangles(terrain: &RuntimeTerrain, area: &Area, soup: &mut Soup) {
    let cell = VISUAL_CELLS as f64 / HEIGHT_CELLS as f64;
    let mul_xy = soup.mul_xy as f64;

    terrain.query_visible(&area.planes, |patch| {
        let origin = [patch.x, patch.y].map(|p| p as f64 * VISUAL_CELLS as f64);
        let heights = patch.height.iter().flatten();
        soup.max_height = heights.fold(soup.max_height, |max, &h| max.max(h as f32));

        for row in 0..HEIGHT_CELLS {
            for col in 0..HEIGHT_CELLS {
                let x0 = ((origin[0] + col as f64 * cell) * mul_xy) as f32;
                let y0 = ((origin[1] + row as f64 * cell) * mul_xy) as f32;
                let x1 = (x0 as f64 + cell * mul_xy) as f32;
                let y1 = (y0 as f64 + cell * mul_xy) as f32;
                let z = |r: usize, c: usize| patch.height[row + r][col + c] as f32 * soup.mul_z;
                let v00 = [x0, y0, z(0, 0)];
                let v10 = [x1, y0, z(0, 1)];
                let v01 = [x0, y1, z(1, 0)];
                let v11 = [x1, y1, z(1, 1)];

                let surface = Surface::of_terrain(patch.visual[2 * row][2 * col]);
                let is_flipped = (patch.diag >> (row * HEIGHT_CELLS + col)) & 1 != 0;
                let triangles = if is_flipped {
                    [[v01, v00, v10], [v01, v10, v11]]
                } else {
                    [[v00, v11, v01], [v00, v10, v11]]
                };
                for tri in triangles {
                    soup.push(tri, surface);
                }
            }
        }
    });
}

/// Collect the triangles of all loaded meshes that touch `area`.
pub fn collect_world_triangles(
    world: &RuntimeWorld,
    mesh_registry: &MeshRegistry,
    area: &Area,
    soup: &mut Soup,
) {
    for instance in world.query_area(&area.planes) {
        if let RuntimeInstance::Mesh { mesh_id, tm, .. } = instance
            && let Some(mesh) = mesh_registry.loaded.get(mesh_id)
        {
            collect_mesh_triangles(mesh, tm, soup);
        }
    }
}

fn collect_mesh_triangles(mesh: &AkmMesh, tm: &[f64; 16], soup: &mut Soup) {
    for face in &mesh.faces {
        let [Some(a), Some(b), Some(c)] = face.indices.map(|i| mesh.vertices.get(i as usize))
        else {
            continue;
        };
        if [a, b, c].iter().any(|v| v.alpha > LEAF_ALPHA) {
            continue;
        }
        // C++ measures the plane from the last vertex.
        let tri = [c, a, b].map(|v| {
            let [x, y, z] = transform_mesh_vertex(tm, v.x, v.y, v.z);
            soup.max_height = soup.max_height.max(z);
            [x * soup.mul_xy, y * soup.mul_xy, z * soup.mul_z]
        });
        let surface = Surface::of_face([a, b, c].map(|v| [v.r, v.g, v.b]));
        soup.push(tri, surface);
    }
}

fn transform_mesh_vertex(tm: &[f64; 16], x: f32, y: f32, z: f32) -> [f32; 3] {
    let x = x as f64;
    let y = y as f64;
    let z = z as f64;
    [
        (tm[0] * x + tm[4] * y + tm[8] * z + tm[12]) as f32,
        (tm[1] * x + tm[5] * y + tm[9] * z + tm[13]) as f32,
        (tm[2] * x + tm[6] * y + tm[10] * z + tm[14]) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_terrain::{A3dTerrain, TerrainPatch};
    use crate::asset_loader::a3d_world::{A3dWorld, DEFAULT_MATERIAL_KEY, WorldInstance};
    use crate::asset_loader::akm_mesh::{AkmFace, AkmMesh, AkmVertex};
    use crate::asset_loader::constants::HEIGHT_CELLS_PLUS_ONE;
    use crate::render::assembly::MeshRegistry;
    use crate::world::instance::{INST_USE_TREE, INST_VISIBLE};

    fn make_flat_patch(x: i32, y: i32, height: u16) -> TerrainPatch {
        TerrainPatch {
            x,
            y,
            height: [[height; HEIGHT_CELLS_PLUS_ONE]; HEIGHT_CELLS_PLUS_ONE],
            visual: [[1u16; VISUAL_CELLS]; VISUAL_CELLS],
            diag: 0,
        }
    }

    #[test]
    fn test_collect_terrain_triangles_produces_32_per_patch() {
        // R16-F195: One patch with HEIGHT_CELLS=4 must produce 4*4*2 = 32 triangles
        let terrain_data = A3dTerrain {
            patches: vec![make_flat_patch(0, 0, 160)], // height=160 -> 10.0 world
        };
        let terrain = RuntimeTerrain::build_from_parsed(&terrain_data);

        let mut soup = Soup::new(1.0, 1.0, 0.0);

        collect_terrain_triangles(
            &terrain,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );

        assert_eq!(
            soup.items.len(),
            32,
            "One patch must produce 32 triangles, got {}",
            soup.items.len()
        );
    }

    #[test]
    fn test_collect_terrain_triangles_empty_terrain() {
        let terrain = RuntimeTerrain::default();
        let mut soup = Soup::new(1.0, 1.0, 0.0);
        collect_terrain_triangles(
            &terrain,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );
        assert!(
            soup.items.is_empty(),
            "Empty terrain should produce no triangles"
        );
    }

    #[test]
    fn test_collect_terrain_triangles_multiple_patches() {
        let terrain_data = A3dTerrain {
            patches: vec![make_flat_patch(0, 0, 160), make_flat_patch(1, 0, 160)],
        };
        let terrain = RuntimeTerrain::build_from_parsed(&terrain_data);

        let mut soup = Soup::new(1.0, 1.0, 0.0);

        collect_terrain_triangles(
            &terrain,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );

        assert_eq!(
            soup.items.len(),
            64,
            "Two patches must produce 64 triangles, got {}",
            soup.items.len()
        );
    }

    #[test]
    fn test_collect_terrain_triangles_has_surface() {
        let mut patch = make_flat_patch(0, 0, 160);
        patch.visual[0][0] = 4;
        let terrain_data = A3dTerrain {
            patches: vec![patch],
        };
        let terrain = RuntimeTerrain::build_from_parsed(&terrain_data);

        let mut soup = Soup::new(1.0, 1.0, 0.0);
        collect_terrain_triangles(
            &terrain,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );

        let rocks = soup.items.iter().filter(|s| s.surface == Surface::Rock);
        assert_eq!(rocks.count(), 2, "one cell of two triangles is rock");
    }

    #[test]
    fn test_collect_world_triangles_real_mesh() {
        // Create a world with one mesh instance
        let mut tm = [0.0; 16];
        tm[0] = 1.0;
        tm[5] = 1.0;
        tm[10] = 1.0;
        tm[15] = 1.0;
        tm[12] = 5.0; // translate X
        tm[13] = 5.0;
        tm[14] = 5.0;

        let world_data = A3dWorld {
            format_version: 1,
            instances: vec![WorldInstance::Mesh {
                mesh_id: "test.akm".to_string(),
                inst_name: "test_inst".to_string(),
                tm,
                flags: INST_VISIBLE | INST_USE_TREE,
                story_id: -1,
                material_key: DEFAULT_MATERIAL_KEY,
                uid: 0,
            }],
        };
        let world = RuntimeWorld::build_from_parsed(&world_data);
        let mut registry = MeshRegistry::default();
        registry.loaded.insert(
            "test.akm".to_string(),
            AkmMesh {
                vertices: vec![
                    AkmVertex {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                        r: 255,
                        g: 0,
                        b: 0,
                        alpha: 0,
                    },
                    AkmVertex {
                        x: 1.0,
                        y: 0.0,
                        z: 0.0,
                        r: 255,
                        g: 0,
                        b: 0,
                        alpha: 0,
                    },
                    AkmVertex {
                        x: 0.0,
                        y: 1.0,
                        z: 0.0,
                        r: 255,
                        g: 0,
                        b: 0,
                        alpha: 0,
                    },
                ],
                faces: vec![AkmFace {
                    indices: [0, 1, 2],
                    freestyle: false,
                }],
                edges: vec![],
            },
        );

        let mut soup = Soup::new(1.0, 1.0, 0.0);

        collect_world_triangles(
            &world,
            &registry,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );

        assert_eq!(
            soup.items.len(),
            1,
            "One loaded AKM face should produce one collision triangle, got {}",
            soup.items.len()
        );
    }

    #[test]
    fn test_collect_world_triangles_empty_world() {
        let world = RuntimeWorld::default();
        let mut soup = Soup::new(1.0, 1.0, 0.0);
        let registry = MeshRegistry::default();
        collect_world_triangles(
            &world,
            &registry,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );
        assert!(
            soup.items.is_empty(),
            "Empty world should produce no triangles"
        );
    }

    #[test]
    fn test_collect_world_triangles_unloaded_mesh_is_skipped() {
        let mut tm = [0.0; 16];
        tm[0] = 1.0;
        tm[5] = 1.0;
        tm[10] = 1.0;
        tm[15] = 1.0;

        let world_data = A3dWorld {
            format_version: 1,
            instances: vec![WorldInstance::Mesh {
                mesh_id: "missing.akm".to_string(),
                inst_name: "missing_inst".to_string(),
                tm,
                flags: INST_VISIBLE | INST_USE_TREE,
                story_id: -1,
                material_key: DEFAULT_MATERIAL_KEY,
                uid: 0,
            }],
        };
        let world = RuntimeWorld::build_from_parsed(&world_data);
        let registry = MeshRegistry::default();

        let mut soup = Soup::new(1.0, 1.0, 0.0);
        collect_world_triangles(
            &world,
            &registry,
            &Area::around_path([0.0; 2], [0.0; 2], 40.0),
            &mut soup,
        );

        assert!(
            soup.items.is_empty(),
            "Unloaded meshes should not synthesize bbox collisions"
        );
    }

    #[test]
    fn test_collect_world_triangles_far_mesh_excluded() {
        let mut tm = [0.0; 16];
        tm[0] = 1.0;
        tm[5] = 1.0;
        tm[10] = 1.0;
        tm[15] = 1.0;
        tm[12] = 1000.0; // Far away
        tm[13] = 1000.0;
        tm[14] = 1000.0;

        let world_data = A3dWorld {
            format_version: 1,
            instances: vec![WorldInstance::Mesh {
                mesh_id: "far.akm".to_string(),
                inst_name: "far_inst".to_string(),
                tm,
                flags: INST_VISIBLE | INST_USE_TREE,
                story_id: -1,
                material_key: DEFAULT_MATERIAL_KEY,
                uid: 0,
            }],
        };
        let world = RuntimeWorld::build_from_parsed(&world_data);
        let registry = MeshRegistry::default();

        let mut soup = Soup::new(1.0, 1.0, 0.0);
        collect_world_triangles(
            &world,
            &registry,
            &Area::around_path([0.0; 2], [0.0; 2], 5.0),
            &mut soup,
        );

        assert!(
            soup.items.is_empty(),
            "Far mesh should not be collected, got {} triangles",
            soup.items.len()
        );
    }

    #[test]
    fn test_compute_plane_normal() {
        let v0 = [0.0, 0.0, 0.0f32];
        let v1 = [1.0, 0.0, 0.0];
        let v2 = [0.0, 1.0, 0.0];
        let plane = compute_plane(&v0, &v1, &v2);
        // Normal should point in +Z for CCW triangle on XY plane
        assert!((plane[0]).abs() < 1e-6);
        assert!((plane[1]).abs() < 1e-6);
        assert!((plane[2] - 1.0).abs() < 1e-6);
        assert!((plane[3]).abs() < 1e-6); // passes through origin
    }
}
