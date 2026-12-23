//! Terrain placement on the real map: patches must tile, and frustum culling
//! must never change the rendered result.

use asciicker_engine::asset_loader::a3d_terrain::parse_terrain_section;
use asciicker_engine::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::sample_buffer::SampleBuffer;
use asciicker_engine::render::terrain_shader::render_patch;
use asciicker_engine::terrain::RuntimeTerrain;

static MAP: &[u8] = include_bytes!("../../ORIGINALGAMEgame_map_y8.a3d");
const W: i32 = 484;
const H: i32 = 274;

fn load() -> RuntimeTerrain {
    let (terrain, _) = parse_terrain_section(MAP).expect("terrain section");
    RuntimeTerrain::build_from_parsed(&terrain)
}

fn camera_at(terrain: &RuntimeTerrain, [x, y]: [f32; 2], yaw: f32) -> GameCamera {
    let ground = terrain
        .interpolate_height(x as f64, y as f64)
        .expect("on terrain");
    let mut camera = GameCamera {
        pos: [x, y, ground as f32 * HEIGHT_SCALE as f32],
        yaw,
        ..Default::default()
    };
    camera.update(W as f64, H as f64);
    camera.extract_frustum_planes(W as f64, H as f64);
    camera
}

fn render(terrain: &RuntimeTerrain, camera: &GameCamera, cull: bool) -> (SampleBuffer, usize) {
    let mut buf = SampleBuffer::new(240, 135);
    let planes: &[[f64; 4]] = if cull { &camera.frustum_planes } else { &[] };
    let mut patches = 0;
    terrain.query_visible(planes, |p| {
        patches += 1;
        render_patch(
            &mut buf.samples,
            W,
            H,
            p,
            p.x,
            p.y,
            camera,
            Some(55.0),
            true,
        );
    });
    (buf, patches)
}

/// The map stores each shared edge twice. If horizontally adjacent patches agree
/// on it, they must be drawn exactly one patch width apart.
#[test]
fn neighbouring_patches_share_edge_heights() {
    let terrain = load();
    let (mut shared, mut equal) = (0, 0);
    terrain.for_each_patch(|p| {
        if let Some(east) = terrain.get_patch_at(p.x + 1, p.y) {
            for row in 0..=HEIGHT_CELLS {
                shared += 1;
                equal += (p.height[row][HEIGHT_CELLS] == east.height[row][0]) as usize;
            }
        }
    });
    assert!(shared > 20_000);
    // One vertex in the shipped map disagrees by itself; everything else matches.
    assert!(
        shared - equal <= 1,
        "patch edges must line up: {equal}/{shared}"
    );
}

#[test]
fn culling_drops_patches_but_never_changes_output() {
    let terrain = load();
    for yaw in [45.0, 135.0, 225.0, 315.0] {
        let camera = camera_at(&terrain, [0.0, 15.0], yaw);
        let (culled, drawn) = render(&terrain, &camera, true);
        let (full, total) = render(&terrain, &camera, false);
        assert!(
            drawn * 4 < total,
            "yaw {yaw}: culled only to {drawn}/{total}"
        );
        let differing = culled
            .samples
            .iter()
            .zip(&full.samples)
            .filter(|(a, b)| bytemuck::bytes_of(*a) != bytemuck::bytes_of(*b))
            .count();
        assert_eq!(
            differing, 0,
            "yaw {yaw}: culling changed {differing} samples"
        );
    }
}
