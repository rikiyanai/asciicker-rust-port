//! The shader shows what [`Layers::compose`] says, which the other tests look at. Draws into a
//! texture, without a window.
//!
//! It needs a graphics card or a driver that does without: `cargo test --test gpu_glide -- --ignored`.
//! `WGPU_BACKEND=gl` tests the translation to GLSL, which browsers with WebGL get as well.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::output::gpu_plugin::AsciiGpuPlugin;
use asciicker_engine::output::gpu_types::AsciiRenderConfig;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::extended_cells::ExtendedCells;
use asciicker_engine::render::glide::{Layer, Layers};
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use bevy::app::ScheduleRunnerPlugin;
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::image::ImageLoaderSettings;
use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::window::ExitCondition;
use image::RgbaImage;

const SIZE: [u32; 2] = [48, 84];
const FONT: u32 = 12;
/// The width is a multiple of 64, so that the rows are read back without gaps.
const PICTURE: [u32; 2] = [576, 1008];

/// The grid and its layers for one picture of a walk.
fn draw(world: &mut World, schedule: &mut Schedule, frame: u32, perspective: bool) {
    let pos = [29.43 - 0.034 * frame as f32, 51.82 + 0.079 * frame as f32];
    scene::set_view(world, pos, 45.0, perspective, 0);
    let pos = world.resource::<GameCamera>().pos;
    world.resource_mut::<SpriteQueue>().push(SpriteRenderEntry {
        sprite_name: "player-0000.xp".into(),
        pos,
        is_character: true,
        ..default()
    });
    schedule.run(world);
}

fn compose(grid: &AsciiCellGrid, layers: &Layers, font: &RgbaImage) -> Vec<[u8; 3]> {
    layers.compose(grid, FONT as i32, |grid, i, [x, y]| {
        let glyph = u32::from(grid.char_indices[i]) % 256;
        let at = [glyph % 16 * FONT + x as u32, glyph / 16 * FONT + y as u32];
        let color = if font.get_pixel(at[0], at[1])[0] > 127 {
            grid.fg_colors[i]
        } else {
            grid.bg_colors[i]
        };
        [color[0], color[1], color[2]]
    })
}

#[test]
#[ignore = "needs a graphics card"]
fn the_shader_draws_the_composed_picture() {
    let mut world = scene::load();
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world.insert_resource(Layers {
        is_on: true,
        ..default()
    });
    world.resource_mut::<GameCamera>().glides = true;
    let mut schedule = Schedule::default();
    schedule.add_systems(render_pipeline_system);

    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let font = image::open(assets.join("fonts/cp437_12x12.png"));
    let font = font.expect("font").to_rgba8();

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(AssetPlugin {
                file_path: assets.to_string_lossy().into_owned(),
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>(),
    )
    .add_plugins(ScheduleRunnerPlugin::default());
    let atlas = app.world().resource::<AssetServer>().load_with_settings(
        "fonts/cp437_12x12.png",
        |settings: &mut ImageLoaderSettings| settings.is_srgb = false,
    );
    let mut target = Image::new_fill(
        Extent3d {
            width: PICTURE[0],
            height: PICTURE[1],
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0; 4],
        TextureFormat::bevy_default(),
        RenderAssetUsages::default(),
    );
    target.texture_descriptor.usage |=
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC | TextureUsages::TEXTURE_BINDING;
    let is_bgra = target.texture_descriptor.format == TextureFormat::Bgra8UnormSrgb;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(target);
    app.insert_resource(AsciiRenderConfig {
        font_width: FONT,
        font_height: FONT,
        origin: [0; 2],
        font_atlas_handle: atlas,
    })
    .insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]))
    .init_resource::<Layers>()
    .init_resource::<ExtendedCells>()
    .add_plugins(AsciiGpuPlugin);
    app.finish();
    app.cleanup();
    let world_of_app = app.world_mut();
    world_of_app.spawn((
        Camera2d,
        Msaa::Off,
        RenderTarget::Image(target.clone().into()),
    ));
    let read = Arc::new(Mutex::new(Vec::new()));
    let writer = read.clone();
    world_of_app
        .spawn(Readback::texture(target))
        .observe(move |event: On<ReadbackComplete>| *writer.lock().unwrap() = event.data.clone());

    for (frame, perspective) in [
        (0, false),
        (1, false),
        (3, false),
        (6, false),
        (2, true),
        (5, true),
    ] {
        draw(&mut world, &mut schedule, frame, perspective);
        let grid = world.resource::<AsciiCellGrid>().clone();
        let layers = world.resource::<Layers>();
        let expected = compose(&grid, layers, &font);
        assert!(layers.shift.is_some(), "nothing glides");
        let still = compose(&grid, &Layers::default(), &font);
        let glided = expected.iter().zip(&still).filter(|(a, b)| a != b);
        let glided = glided.count();
        assert!(glided > expected.len() / 20, "only {glided} pixels glide");
        assert!(layers.cells.iter().any(|l| matches!(l, Layer::Moving(_))));
        let layers = Layers {
            is_on: true,
            shift: layers.shift,
            ground: layers.ground.clone(),
            cells: layers.cells.clone(),
        };
        app.insert_resource(grid).insert_resource(layers);

        // Pictures come back some frames later, the first ones before the shader is compiled.
        let count = |pixels: &[u8]| {
            let pixels = pixels.as_chunks::<4>().0.iter().zip(&expected);
            let differs = |(pixel, wanted): &(&[u8; 4], &[u8; 3])| {
                let order = if is_bgra { [2, 1, 0] } else { [0, 1, 2] };
                (0..3).any(|i| pixel[order[i]].abs_diff(wanted[i]) > 2)
            };
            pixels.filter(differs).count()
        };
        let start = Instant::now();
        let mut fewest = usize::MAX;
        // A shift is rounded to 1/127 cell for the shader: some characters are a pixel off then.
        let allowed = expected.len() / 200;
        while start.elapsed() < Duration::from_secs(8) && fewest > allowed {
            app.update();
            let pixels = read.lock().unwrap();
            if pixels.len() == 4 * expected.len() {
                fewest = fewest.min(count(&pixels));
            }
        }
        println!(
            "picture {frame}, perspective {perspective}: {fewest} of {} pixels differ",
            expected.len()
        );
        assert!(fewest <= allowed, "{fewest} pixels differ");
    }
}
