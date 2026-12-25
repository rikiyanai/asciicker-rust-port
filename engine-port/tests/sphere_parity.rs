//! Compares frames and minimaps of maps that cover a sphere with the C++ renderer in `numabe`.
//!
//! `golden/numabe_sphere_frames/views.txt` lists the views and `actors.txt` who stands there;
//! `scripts/cp437_reference/record_sphere_frames.sh` records them.

#[path = "common/golden.rs"]
mod golden;
#[allow(dead_code)]
#[path = "common/scene.rs"]
mod scene;

use std::path::Path;

use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::assembly::{MeshRegistry, RuntimeMaterials};
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::spherical::Planet;
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use asciicker_engine::render::types::AnsiCell;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::ui::UiCells;
use asciicker_engine::ui::data::{ActorKind, LocalVitals, MapMarker, RemoteActor};
use asciicker_engine::ui::minimap::Minimap;
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::movement::spherical::{Sphere, SpherePose};
use bevy::prelude::*;

use golden::{check_frame, number, read_gz, read_table};

/// The copy that `fetch_assets.sh` makes of a map of the runtime.
fn port_map(map: &str) -> Option<String> {
    let name = map.strip_prefix("numabe/assets/a3d/").expect("map");
    let copy = format!("a3d/numabe/{name}");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let exists = assets.join(&copy).is_file();
    if !exists {
        eprintln!("NOT COMPARED with the runtime: {copy}, see scripts/fetch_assets.sh");
    }
    exists.then_some(copy)
}

fn ground(world: &World, [x, y]: [f32; 2]) -> f32 {
    let height = world
        .resource::<RuntimeTerrain>()
        .interpolate_height(x as f64, y as f64);
    height.expect("a view is not on the terrain") as f32 * HEIGHT_SCALE as f32
}

/// The pose of someone who did not walk yet, turned as if carried around.
fn turned(pose: SpherePose, degrees: f64) -> SpherePose {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let north = pose.north();
    SpherePose {
        east: std::array::from_fn(|i| cos * pose.east[i] + sin * north[i]),
        ..pose
    }
}

/// Places and actors in all directions from the player, as the recorder has them.
fn dots([x, y, _]: [f32; 3]) -> (Vec<MapMarker>, Vec<RemoteActor>) {
    let actor = |kind, pos: [f32; 2]| RemoteActor {
        kind,
        name: default(),
        pos: [pos[0], pos[1], 0.0],
        is_alive: true,
        lag_ms: None,
        sprite: String::new(),
    };
    let ways = (0..8u8).map(|n| {
        let (sin, cos) = (n as f32 * std::f32::consts::FRAC_PI_4 + 0.3).sin_cos();
        let way = 50.0 + 27.0 * n as f32;
        (n, way * cos, way * sin)
    });
    let markers = ways.clone().map(|(n, dx, dy)| MapMarker {
        name: format!("p{n}").into(),
        label: default(),
        pos: [x - dx, y + dy],
        fg: 40 + n,
        glyph: b'A' + n,
        kind: 0,
    });
    let actors = ways.flat_map(|(n, dx, dy)| {
        let kind = [ActorKind::Creature, ActorKind::Enemy][n as usize % 2];
        [
            actor(kind, [x + dx, y + dy]),
            actor(ActorKind::Player, [x - dy, y - dx]),
        ]
    });
    (markers.collect(), actors.collect())
}

fn check_minimap(world: &World, name: &str, yaw: f32) -> Option<String> {
    let camera = world.resource::<GameCamera>();
    let (markers, actors) = dots(camera.pos);
    let local = LocalVitals {
        pos: camera.pos,
        dir: 90.0,
        yaw,
        ..default()
    };
    let mut cells = UiCells::from_cells(60, vec![AnsiCell::default(); 60 * 30]);
    let map = Minimap {
        local: &local,
        zoom: 1.0,
        planet: camera.planet.as_ref(),
        actors: &actors,
        markers: &markers,
        water: 55.0,
        terrain: world.resource::<RuntimeTerrain>(),
        materials: &world.resource::<RuntimeMaterials>().0,
        world: world.resource::<RuntimeWorld>(),
        meshes: &world.resource::<MeshRegistry>().loaded,
    };
    map.paint(&mut cells);
    let expected = read_gz(&format!("numabe_sphere_frames/{name}.minimap.cells.gz"));
    assert_eq!(expected.len(), 3 * cells.cells().len(), "{name}");
    let pairs = cells.cells().iter().zip(expected.chunks(3));
    let differing = pairs.filter(|(cell, expected)| [cell.gl, cell.fg, cell.bk] != **expected);
    let differing = differing.count();
    println!("{name}: {differing} cells of the minimap differ");
    (differing > 0).then(|| format!("{name}: {differing} cells of the minimap differ"))
}

#[test]
fn frames_match_the_renderer_of_numabe() {
    let actors = read_table("numabe_sphere_frames/actors.txt");
    let mut loaded: Option<(String, World, Schedule)> = None;
    let mut failures = Vec::new();
    for view in read_table("numabe_sphere_frames/views.txt") {
        let [name, map] = [&view[0], &view[1]];
        let numbers: Vec<f32> = view[2..].iter().map(|field| number(field)).collect();
        let &[kappa, ax, ay, az, x, y, up, yaw, turn, first_person, pitch] = &numbers[..] else {
            panic!("bad view: {view:?}");
        };
        if loaded.as_ref().is_none_or(|(loaded, ..)| loaded != map) {
            let Some(copy) = port_map(map) else { continue };
            let mut world = scene::load_map(Some(&copy));
            world.resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
            // One of the maps is flat, and is only drawn as a sphere here. Spheres have no shadows.
            let mut terrain = world.resource_mut::<RuntimeTerrain>();
            terrain.for_each_patch_mut(|patch| patch.dark = 0);
            // In numabe the sprites of the map stand still, such as fires. In engine/ they do not.
            for instance in &mut world.resource_mut::<RuntimeWorld>().instances {
                if let RuntimeInstance::Sprite { reps, .. } = instance {
                    *reps = [0; 4];
                }
            }
            let mut schedule = Schedule::default();
            schedule.add_systems(render_pipeline_system);
            loaded = Some((map.clone(), world, schedule));
        }
        let (_, world, schedule) = loaded.as_mut().expect("map");
        if scene::lacks_meshes(world) {
            continue;
        }

        // Every view was rendered from scratch, without a previous camera to align to.
        world.insert_resource(GameCamera::default());
        scene::set_view(world, [x, y], yaw, true, 0);
        let height = ground(world, [x, y]) + up;
        let sphere = Sphere::new(kappa, [ax, ay, az]).expect("curvature");
        let config = world.resource::<RenderConfig>();
        let [width, height_] = [config.sample_width(), config.sample_height()].map(f64::from);
        let mut camera = world.resource_mut::<GameCamera>();
        camera.pos[2] = height;
        camera.planet = Some(Planet {
            sphere,
            pose: turned(sphere.pose_at(x, y), turn as f64),
            first_person: first_person == 1.0,
            pitch,
        });
        camera.update(width, height_);
        camera.extract_frustum_planes(width, height_);

        for actor in actors.iter().filter(|actor| actor[0] == *map) {
            let [x, y, yaw] = [2, 3, 4].map(|i| number(&actor[i]));
            let entry = SpriteRenderEntry {
                sprite_name: actor[1].clone(),
                pos: [x, y, ground(world, [x, y])],
                yaw,
                anim: number(&actor[5]),
                frame: number(&actor[6]),
                ..default()
            };
            world.resource_mut::<SpriteQueue>().push(entry);
        }
        schedule.run(world);
        let grid = world.resource::<AsciiCellGrid>();
        failures.extend(check_frame("numabe_sphere_frames", name, grid));
        failures.extend(check_minimap(world, name, yaw));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
