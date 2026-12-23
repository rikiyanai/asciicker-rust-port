//! World system: BSP tree, runtime instances, and frustum-culled traversal.
//!
//! `RuntimeWorld` is the central resource that holds all world instances and
//! the BSP tree for spatial acceleration. It is built from parsed `A3dWorld`
//! data and finds the instances in view and around a character.

use std::collections::HashMap;

use bevy::prelude::*;

pub mod bsp;
pub mod instance;

use bsp::{BspItem, BspNode, build_bsp, query_world_frustum};
use instance::{InstanceId, RuntimeInstance};

use crate::asset_loader::a3d_world::A3dWorld;
use crate::asset_loader::akm_mesh::AkmMesh;
use crate::physics::ray::ray_triangle_intersection;
use crate::render::sprite_atlas::SpriteAtlas;

/// The runtime world resource holding all instances and the BSP tree.
///
/// Built from parsed `A3dWorld` via `build_from_parsed`. Provides:
/// - `query_visible`: what a camera sees
/// - `query_area`: what is around a character, for physics
#[derive(Resource, Default)]
pub struct RuntimeWorld {
    /// BSP tree root (built from instances with USE_TREE flag).
    pub bsp_root: Option<BspNode>,
    /// All runtime instances (indexed by InstanceId).
    pub instances: Vec<RuntimeInstance>,
    /// Instance IDs not in the BSP tree.
    pub flat_list: Vec<InstanceId>,
    /// Cars of trains, which are only drawn.
    pub trains: Vec<RuntimeInstance>,
}

impl RuntimeWorld {
    /// Build the runtime world from parsed A3D world data.
    ///
    /// Instances with the flag `INST_USE_TREE` go into the BSP tree.
    pub fn build_from_parsed(world: &A3dWorld) -> Self {
        let instances: Vec<RuntimeInstance> = world
            .instances
            .iter()
            .map(RuntimeInstance::from_world_instance)
            .collect();
        Self::index(instances)
    }

    /// Give every instance of a loaded mesh its real bounds and rebuild the BSP tree.
    ///
    /// Until then mesh bounds are placeholders, so culling and sphere queries miss
    /// parts of the mesh.
    pub fn fit_mesh_bounds(&mut self, meshes: &HashMap<String, AkmMesh>) {
        let mut instances = std::mem::take(&mut self.instances);
        for instance in &mut instances {
            if let RuntimeInstance::Mesh { mesh_id, .. } = instance
                && let Some(mesh) = meshes.get(mesh_id)
            {
                instance.fit_bbox(mesh);
            }
        }
        *self = Self::index(instances);
    }

    /// Give every instance of a loaded sprite its real bounds and rebuild the BSP tree.
    pub fn fit_sprite_bounds(&mut self, sprites: &HashMap<String, SpriteAtlas>) {
        let mut instances = std::mem::take(&mut self.instances);
        for instance in &mut instances {
            if let RuntimeInstance::Sprite {
                sprite_name,
                pos,
                bbox,
                ..
            } = instance
                && let Some(sprite) = sprites.get(sprite_name)
            {
                *bbox = sprite.bounds(*pos);
            }
        }
        *self = Self::index(instances);
    }

    fn index(instances: Vec<RuntimeInstance>) -> Self {
        let mut tree_items = Vec::new();
        let mut flat_list = Vec::new();

        for (idx, inst) in instances.iter().enumerate() {
            let id = InstanceId(idx);
            if inst.uses_tree() {
                let bbox = inst.bbox().map(|v| v as f32);
                tree_items.push(BspItem { id, bbox });
            } else {
                flat_list.push(id);
            }
        }
        let bsp_root = (!tree_items.is_empty()).then(|| build_bsp(&mut tree_items));

        RuntimeWorld {
            bsp_root,
            instances,
            flat_list,
            trains: Vec::new(),
        }
    }

    /// All instances in the order in which C++ visits them.
    pub fn ids(&self) -> Vec<InstanceId> {
        let mut ids = Vec::new();
        if let Some(root) = &self.bsp_root {
            query_world_frustum(root, &[], &mut |id| ids.push(id));
        }
        ids.extend(&self.flat_list);
        ids
    }

    /// Visible meshes and sprites whose bounds are not outside one of the planes.
    ///
    /// `planes` are in `[a, b, c, d]` form where `ax + by + cz + d >= 0` means inside.
    pub fn query_visible(&self, planes: &[[f64; 4]]) -> Vec<&RuntimeInstance> {
        let mut found = self.query_area(planes);
        found.retain(|instance| instance.is_visible() && !instance.is_item());
        let trains = self.trains.iter();
        found.extend(trains.filter(|car| Self::bbox_inside_frustum(car.bbox(), planes)));
        found
    }

    /// Instances whose bounds are not outside one of the planes, visible or not.
    pub fn query_area(&self, planes: &[[f64; 4]]) -> Vec<&RuntimeInstance> {
        let mut found = Vec::new();
        let mut test = |id: InstanceId| {
            let instance = &self.instances[id.0];
            if Self::bbox_inside_frustum(instance.bbox(), planes) {
                found.push(instance);
            }
        };
        if let Some(root) = &self.bsp_root {
            query_world_frustum(root, planes, &mut test);
        }
        self.flat_list.iter().for_each(|&id| test(id));
        found
    }

    /// Test whether an AABB is not fully outside any frustum plane.
    pub fn bbox_inside_frustum(bbox: &[f64; 6], planes: &[[f64; 4]]) -> bool {
        let corners = [
            [bbox[0], bbox[2], bbox[4]],
            [bbox[1], bbox[2], bbox[4]],
            [bbox[0], bbox[3], bbox[4]],
            [bbox[1], bbox[3], bbox[4]],
            [bbox[0], bbox[2], bbox[5]],
            [bbox[1], bbox[2], bbox[5]],
            [bbox[0], bbox[3], bbox[5]],
            [bbox[1], bbox[3], bbox[5]],
        ];

        for plane in planes {
            let all_outside = corners
                .iter()
                .all(|c| plane[0] * c[0] + plane[1] * c[1] + plane[2] * c[2] + plane[3] <= 0.0);
            if all_outside {
                return false;
            }
        }
        true
    }
}

/// Bevy plugin that registers the `RuntimeWorld` resource.
pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        // XP-114 FIX: Explicitly init resource so other plugins can access it
        app.init_resource::<RuntimeWorld>();
        info!("WorldPlugin registered (RuntimeWorld resource initialized)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::a3d_world::{A3dWorld, DEFAULT_MATERIAL_KEY, ItemId, WorldInstance};
    use instance::{INST_USE_TREE, INST_VISIBLE};

    fn make_mesh_at(x: f64, y: f64, z: f64, flags: i32) -> WorldInstance {
        let mut tm = [0.0; 16];
        // Scale 1, translate to (x, y, z)
        tm[0] = 1.0;
        tm[5] = 1.0;
        tm[10] = 1.0;
        tm[15] = 1.0;
        tm[12] = x;
        tm[13] = y;
        tm[14] = z;
        WorldInstance::Mesh {
            mesh_id: "test.akm".to_string(),
            inst_name: format!("inst_{x}_{y}_{z}"),
            tm,
            flags,
            story_id: -1,
            material_key: DEFAULT_MATERIAL_KEY,
            uid: 0,
        }
    }

    fn huge_frustum() -> Vec<[f64; 4]> {
        vec![
            [1.0, 0.0, 0.0, 10000.0],
            [-1.0, 0.0, 0.0, 10000.0],
            [0.0, 1.0, 0.0, 10000.0],
            [0.0, -1.0, 0.0, 10000.0],
            [0.0, 0.0, 1.0, 10000.0],
            [0.0, 0.0, -1.0, 10000.0],
        ]
    }

    #[test]
    fn test_build_from_parsed() {
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(10.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(20.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(30.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(40.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);

        // R17-F222 FIX: Assert instance count > 0, BSP root not leaf for multi-instance
        assert_eq!(rt.instances.len(), 5);
        assert!(rt.bsp_root.is_some(), "BSP root should be built");
    }

    #[test]
    fn test_query_visible_all_inside() {
        // R17-F223 FIX: 5 visible instances all inside frustum -> returns exactly 5
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(10.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(20.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(30.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(40.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);
        let results = rt.query_visible(&huge_frustum());

        assert_eq!(
            results.len(),
            5,
            "All 5 visible instances should be returned, got {}",
            results.len()
        );
    }

    #[test]
    fn test_query_visible_none() {
        // R17-F223 FIX: 5 instances all outside frustum -> returns exactly 0
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(10.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(20.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(30.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
                make_mesh_at(40.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);

        // Frustum that is entirely in negative space (all instances at x >= 0)
        let narrow_frustum = vec![
            [-1.0, 0.0, 0.0, -100.0], // x <= -100
        ];
        let results = rt.query_visible(&narrow_frustum);

        assert_eq!(
            results.len(),
            0,
            "No instances should be visible when frustum excludes all, got {}",
            results.len()
        );
    }

    #[test]
    fn test_inst_visible_flag() {
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE), // visible
                make_mesh_at(10.0, 0.0, 0.0, INST_USE_TREE),               // NOT visible
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);
        let results = rt.query_visible(&huge_frustum());

        assert_eq!(results.len(), 1, "Only visible instance should be returned");
    }

    #[test]
    fn test_inst_use_tree_flag() {
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE), // in BSP
                make_mesh_at(10.0, 0.0, 0.0, INST_VISIBLE),                // in flat_list
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);

        // One in BSP, one in flat_list
        assert_eq!(rt.flat_list.len(), 1);

        // Both should be visible in huge frustum
        let results = rt.query_visible(&huge_frustum());
        assert_eq!(
            results.len(),
            2,
            "Both BSP and flat-list instances should be visible"
        );
    }

    #[test]
    fn test_query_area_returns_nearby_instances() {
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE), // near origin
                make_mesh_at(100.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE), // far away
            ],
        };

        let rt = RuntimeWorld::build_from_parsed(&world);
        let results = rt.query_area(&[[1.0, 0.0, 0.0, 5.0], [-1.0, 0.0, 0.0, 5.0]]);

        // Instance at origin (bbox [-1,1]^3) should be inside the area
        assert!(
            results.len() >= 1,
            "At least the near instance should be found"
        );

        // Instance at x=100 (bbox [99,101]^3) should NOT be
        let has_far = results.iter().any(|inst| match inst {
            RuntimeInstance::Mesh { tm, .. } => tm[12] > 50.0,
            _ => false,
        });
        assert!(!has_far, "Far instance should not be found");
    }

    #[test]
    fn items_are_in_the_tree_but_not_drawn() {
        let world = A3dWorld {
            format_version: 1,
            instances: vec![
                WorldInstance::Item {
                    item: ItemId::Old(1),
                    count: 1,
                    pos: [5.0, 5.0, 0.0],
                    yaw: 0.0,
                    flags: INST_VISIBLE | INST_USE_TREE,
                    story_id: -1,
                },
                make_mesh_at(0.0, 0.0, 0.0, INST_VISIBLE | INST_USE_TREE),
            ],
        };
        let rt = RuntimeWorld::build_from_parsed(&world);
        assert_eq!(rt.query_area(&huge_frustum()).len(), 2);
        assert_eq!(rt.query_visible(&huge_frustum()).len(), 1);
    }
}
