//! World meshes and water on the real map: meshes must share the terrain's
//! coordinates, and the water must show the mirrored land.

use std::collections::HashMap;
use std::path::Path;

use asciicker_engine::asset_loader::a3d_terrain::{parse_material_section, parse_terrain_section};
use asciicker_engine::asset_loader::a3d_world::parse_world_section;
use asciicker_engine::asset_loader::akm_mesh::{AkmMesh, parse_akm};
use asciicker_engine::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::math::project_vertex;
use asciicker_engine::render::mesh_shader::render_meshes;
use asciicker_engine::render::sample_buffer::{Sample, SampleBuffer, spare_bits};
use asciicker_engine::render::terrain_shader::render_patches;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;

static MAP: &[u8] = include_bytes!("../../ORIGINALGAMEgame_map_y8.a3d");
const W: i32 = 484;
const H: i32 = 274;
const WATER_Z: f32 = 55.0;

fn load() -> (RuntimeTerrain, RuntimeWorld, MeshRegistry) {
    let (terrain, t) = parse_terrain_section(MAP).expect("terrain section");
    let (_, m) = parse_material_section(&MAP[t..]).expect("material section");
    let world = parse_world_section(&MAP[t + m..]).expect("world section");

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/meshes");
    let loaded: HashMap<String, AkmMesh> = ["bush-1.akm", "tree-2.akm", "tree-3.akm"]
        .into_iter()
        .map(|name| {
            let text = std::fs::read_to_string(dir.join(name)).expect("read mesh");
            (name.to_string(), parse_akm(&text).expect("parse mesh"))
        })
        .collect();
    let mut world = RuntimeWorld::build_from_parsed(&world);
    world.fit_mesh_bounds(&loaded);
    let registry = MeshRegistry {
        loaded,
        ..Default::default()
    };
    (RuntimeTerrain::build_from_parsed(&terrain), world, registry)
}

fn camera_at(pos: [f32; 3], yaw: f32) -> GameCamera {
    let mut camera = GameCamera {
        pos,
        yaw,
        ..Default::default()
    };
    camera.update(W as f64, H as f64);
    camera.extract_frustum_planes(W as f64, H as f64);
    camera
}

fn render_terrain(terrain: &RuntimeTerrain, camera: &GameCamera) -> SampleBuffer {
    let mut buf = SampleBuffer::new(240, 135);
    let mut patches = Vec::new();
    terrain.query_visible(&camera.frustum_planes, |p| patches.push(p));
    render_patches(
        &mut buf.samples,
        W,
        H,
        &patches,
        camera,
        Some(WATER_Z),
        false,
    );
    buf
}

fn draw_reflections(
    buf: &mut SampleBuffer,
    terrain: &RuntimeTerrain,
    world: &RuntimeWorld,
    registry: &MeshRegistry,
    camera: &GameCamera,
) {
    let camera = camera.reflected(WATER_Z);
    let planes = camera.planes_above_water(WATER_Z);
    let mut patches = Vec::new();
    terrain.query_visible(&planes, |p| patches.push(p));
    let water = Some(WATER_Z);
    render_patches(&mut buf.samples, W, H, &patches, &camera, water, true);
    let visible = world.query_visible(&planes);
    let meshes: Vec<_> = visible
        .into_iter()
        .filter_map(|instance| match instance {
            RuntimeInstance::Mesh { mesh_id, tm, .. } => Some((registry.loaded.get(mesh_id)?, tm)),
            _ => None,
        })
        .collect();
    render_meshes(&mut buf.samples, [W, H], &meshes, &camera, water, true);
}

#[test]
fn meshes_are_drawn_where_the_world_places_them() {
    let (_, world, registry) = load();
    let mut checked = 0;
    for instance in &world.instances {
        let RuntimeInstance::Mesh { mesh_id, tm, .. } = instance else {
            continue;
        };
        let Some(mesh) = registry.loaded.get(mesh_id) else {
            continue;
        };
        // Look straight at the middle of the instance: it must appear there.
        let b = instance.bbox();
        let middle = [b[0] + b[1], b[2] + b[3], b[4] + b[5]].map(|sum| sum / 2.0);
        let camera = camera_at(middle.map(|v| v as f32), 45.0);
        let mut buf = SampleBuffer::new(240, 135);
        render_meshes(
            &mut buf.samples,
            [W, H],
            &[(mesh, tm)],
            &camera,
            None,
            false,
        );

        let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
        for (i, sample) in buf.samples.iter().enumerate() {
            if sample.height != Sample::CLEAR_HEIGHT {
                let at = [i as i32 % W, i as i32 / W];
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(at[axis]);
                    hi[axis] = hi[axis].max(at[axis]);
                }
            }
        }
        assert!(
            lo[0] <= W / 2 && W / 2 <= hi[0] && lo[1] <= H / 2 && H / 2 <= hi[1],
            "{mesh_id}: drawn at {lo:?}..{hi:?}, expected around the buffer center"
        );
        checked += 1;
    }
    assert!(checked > 100, "only {checked} instances checked");
}

#[test]
fn mesh_bounds_cover_the_whole_mesh() {
    let (_, world, registry) = load();
    for instance in &world.instances {
        let RuntimeInstance::Mesh {
            mesh_id, tm, bbox, ..
        } = instance
        else {
            continue;
        };
        let Some(mesh) = registry.loaded.get(mesh_id) else {
            continue;
        };
        for v in &mesh.vertices {
            let p = [v.x as f64, v.y as f64, v.z as f64];
            for axis in 0..3 {
                let value =
                    tm[axis] * p[0] + tm[4 + axis] * p[1] + tm[8 + axis] * p[2] + tm[12 + axis];
                assert!(
                    bbox[2 * axis] <= value && value <= bbox[2 * axis + 1],
                    "{mesh_id}: vertex outside its bounds"
                );
            }
        }
    }
}

/// Every reflected sample must lie at or below the water, and land must not change.
///
/// As in C++, the mirror image may cover the lowest `HEIGHT_SCALE / 8` of the shore.
#[test]
fn water_mirrors_the_land_and_leaves_the_land_alone() {
    let (terrain, world, registry) = load();
    let mut reflected = 0;
    for yaw in [45.0, 165.0, 285.0] {
        let camera = camera_at([0.0, 15.0, 100.0], yaw);
        let before = render_terrain(&terrain, &camera);
        assert!(
            before
                .samples
                .iter()
                .all(|s| s.height == Sample::CLEAR_HEIGHT || s.height >= WATER_Z),
            "the lake bed must not be drawn"
        );
        let mut after = render_terrain(&terrain, &camera);
        draw_reflections(&mut after, &terrain, &world, &registry, &camera);
        for (a, b) in after.samples.iter().zip(&before.samples) {
            if b.height >= WATER_Z + HEIGHT_SCALE as f32 / 8.0 {
                assert_eq!(bytemuck::bytes_of(a), bytemuck::bytes_of(b), "land changed");
            } else if a.height != b.height {
                assert!(a.height <= WATER_Z);
                assert_eq!(a.spare & spare_bits::PARITY_MASK, spare_bits::REFLECTION);
                reflected += 1;
            }
        }
    }
    assert!(reflected > 1000, "only {reflected} reflected samples");
}

/// A shore point and its mirror image meet at the water line.
#[test]
fn mirror_image_touches_the_original_at_the_water_line() {
    let camera = camera_at([0.0, 15.0, 100.0], 45.0);
    let mirrored = camera.reflected(WATER_Z);
    let scale = HEIGHT_CELLS as f64;
    for [x, y] in [[0.0, 15.0], [20.0, 30.0], [-25.0, 5.0]] {
        let point = [x * scale, y * scale, WATER_Z as f64];
        let direct = project_vertex(point, &camera, W, H).unwrap();
        let mirror = project_vertex(point, &mirrored, W, H).unwrap();
        for axis in 0..3 {
            assert!(
                (direct[axis] - mirror[axis]).abs() <= 1,
                "{direct:?} {mirror:?}"
            );
        }
    }
}
