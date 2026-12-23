pub mod ascii_cell_grid;
pub mod capture;
pub mod glyph_atlas;
pub mod gpu_plugin;
pub mod gpu_types;
pub mod replay;
pub mod test_pattern;

use bevy::image::ImageLoaderSettings;
use bevy::prelude::*;
use bevy::window::{Window, WindowResized};

use ascii_cell_grid::AsciiCellGrid;
use capture::{VisualCaptureConfig, VisualCaptureState, visual_capture_system};
use gpu_types::AsciiRenderConfig;
use replay::{
    ReplayHarnessConfig, ReplayHarnessState, baseline_apply_replay_system,
    baseline_auto_start_system, baseline_capture_system, baseline_load_trace_system,
    baseline_orbit_trigger_system, baseline_variant_overlay_system,
};

use crate::game::weather::weather_composite_system;
use crate::render::camera::camera_update_system;
use crate::render::config::RenderConfig;
use crate::render::pipeline::render_pipeline_system;

/// Plugin that sets up the ASCII output pipeline.
///
/// Initializes:
/// - `AsciiCellGrid` resource (CPU-side grid data)
/// - `AsciiRenderConfig` resource (font atlas handle + glyph dimensions)
/// - `AsciiGpuPlugin` sub-plugin (render pipeline in RenderApp)
/// - Camera2d entity (required for ViewNode rendering)
/// - Test pattern system (fills grid with checkerboard each frame)
pub struct AsciiOutputPlugin;

impl Plugin for AsciiOutputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WindowResized>();
        app.init_resource::<AsciiCellGrid>();
        app.init_resource::<VisualCaptureConfig>();
        app.init_resource::<VisualCaptureState>();
        app.init_resource::<ReplayHarnessConfig>();
        app.init_resource::<ReplayHarnessState>();

        // Load font atlas with is_srgb=false to ensure Rgba8Unorm format (Pitfall 1).
        // This prevents gamma correction artifacts on data textures.
        let font_atlas_handle: Handle<Image> =
            if let Some(asset_server) = app.world().get_resource::<AssetServer>() {
                asset_server.load_with_settings(
                    "fonts/cp437_10x16.png",
                    |settings: &mut ImageLoaderSettings| {
                        settings.is_srgb = false;
                    },
                )
            } else {
                Handle::default()
            };

        app.insert_resource(AsciiRenderConfig {
            font_width: 10,
            font_height: 16,
            font_atlas_handle,
        });

        app.add_plugins(gpu_plugin::AsciiGpuPlugin);
        app.add_systems(Startup, spawn_camera);
        app.add_systems(
            Update,
            (
                baseline_load_trace_system,
                baseline_auto_start_system,
                baseline_orbit_trigger_system,
                baseline_apply_replay_system,
                visual_capture_system,
            ),
        );
        app.add_systems(
            PostUpdate,
            (
                baseline_variant_overlay_system
                    .after(render_pipeline_system)
                    .after(weather_composite_system),
                baseline_capture_system
                    .after(baseline_variant_overlay_system)
                    .after(render_pipeline_system)
                    .after(weather_composite_system),
            ),
        );
        #[cfg(feature = "test_pattern")]
        app.add_systems(
            Update,
            (
                handle_window_resize.before(camera_update_system),
                test_pattern::test_pattern_system,
            )
                .chain(),
        );
        #[cfg(not(feature = "test_pattern"))]
        app.add_systems(Update, handle_window_resize.before(camera_update_system));
    }
}

/// Spawns a Camera2d entity required for the ViewNode render pipeline.
///
/// The ASCII output shader replaces the camera's normal view content,
/// but a camera entity must exist for the Core2d render graph to execute.
fn spawn_camera(mut commands: Commands) {
    // Msaa::Off disables multisampling — our fullscreen ASCII shader
    // uses sample_count=1 and doesn't benefit from MSAA on geometry edges.
    commands.spawn((Camera2d, Msaa::Off));
}

/// Recalculates `AsciiCellGrid` dimensions when the window is resized.
///
/// Uses the window's **physical** pixel dimensions (not logical) because the WGSL
/// shader's `@builtin(position)` operates in physical pixel space. On HiDPI/Retina
/// displays the physical size is `logical * scale_factor`. Zero-dimension resizes
/// (window minimized or tiny) are ignored. When dimensions change, all three cell
/// arrays (char_indices, fg_colors, bg_colors) are reallocated at the new cell count.
///
/// Updates `RenderConfig` too, and runs before the camera does: a camera set up for
/// the old size would misplace the whole view for one frame.
fn handle_window_resize(
    resize_events: Option<MessageReader<WindowResized>>,
    mut grid: ResMut<AsciiCellGrid>,
    config: Res<AsciiRenderConfig>,
    mut render_config: ResMut<RenderConfig>,
    windows: Query<&Window>,
) {
    let Some(mut resize_events) = resize_events else {
        return;
    };
    // Drain all resize events; only act if at least one arrived this frame.
    if resize_events.read().last().is_none() {
        return;
    }

    // WindowResized reports logical pixels, but the shader samples in physical
    // pixel space. Read physical dimensions directly from the Window component.
    let Some(window) = windows.iter().next() else {
        return;
    };
    let Some((new_w, new_h)) = compute_grid_dimensions(
        window.physical_width() as f32,
        window.physical_height() as f32,
        config.font_width,
        config.font_height,
    ) else {
        return;
    };

    if render_config.ascii_width != new_w || render_config.ascii_height != new_h {
        render_config.ascii_width = new_w;
        render_config.ascii_height = new_h;
    }
    if new_w != grid.width || new_h != grid.height {
        let cell_count = (new_w * new_h) as usize;
        grid.width = new_w;
        grid.height = new_h;
        grid.char_indices = vec![0; cell_count];
        grid.fg_colors = vec![[0, 0, 0, 255]; cell_count];
        grid.bg_colors = vec![[0, 0, 0, 255]; cell_count];
    }
}

/// Compute new grid dimensions from window pixel size and font glyph dimensions.
///
/// Returns `None` if either dimension would be zero (e.g., minimized window).
fn compute_grid_dimensions(
    window_width: f32,
    window_height: f32,
    font_width: u32,
    font_height: u32,
) -> Option<(u32, u32)> {
    let w = window_width as u32 / font_width;
    let h = window_height as u32 / font_height;
    if w == 0 || h == 0 { None } else { Some((w, h)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::camera::GameCamera;

    #[test]
    fn camera_uses_the_new_grid_size_in_the_frame_of_the_resize() {
        let mut app = App::new();
        app.add_message::<WindowResized>()
            .init_resource::<RenderConfig>()
            .init_resource::<GameCamera>()
            .insert_resource(AsciiRenderConfig {
                font_width: 10,
                font_height: 16,
                font_atlas_handle: Handle::default(),
            })
            .insert_resource(AsciiCellGrid::new(240, 135))
            .add_systems(
                Update,
                (
                    camera_update_system,
                    handle_window_resize.before(camera_update_system),
                ),
            );
        let window = app
            .world_mut()
            .spawn(Window {
                resolution: (1600, 896).into(),
                ..default()
            })
            .id();
        app.world_mut().write_message(WindowResized {
            window,
            width: 1600.0,
            height: 896.0,
        });
        app.update();

        let resized = app.world().resource::<GameCamera>().view_ofs;
        app.update();
        let settled = app.world().resource::<GameCamera>().view_ofs;
        assert_eq!(app.world().resource::<RenderConfig>().ascii_width, 160);
        assert_eq!(resized, settled, "the first frame used the old grid size");
        assert_eq!(resized[0], 162.0, "view is centered on 2 * 160 + 4 samples");
    }

    #[test]
    fn resize_1280x720_with_10x16_font() {
        // 1280 / 10 = 128, 720 / 16 = 45
        let result = compute_grid_dimensions(1280.0, 720.0, 10, 16);
        assert_eq!(result, Some((128, 45)));
    }

    #[test]
    fn resize_1920x1080_with_10x16_font() {
        // 1920 / 10 = 192, 1080 / 16 = 67
        let result = compute_grid_dimensions(1920.0, 1080.0, 10, 16);
        assert_eq!(result, Some((192, 67)));
    }

    #[test]
    fn resize_zero_width_returns_none() {
        let result = compute_grid_dimensions(5.0, 720.0, 10, 16);
        assert_eq!(result, None);
    }

    #[test]
    fn resize_zero_height_returns_none() {
        let result = compute_grid_dimensions(1280.0, 10.0, 10, 16);
        assert_eq!(result, None);
    }

    #[test]
    fn resize_default_2400x2160_with_10x16_font() {
        // Physical pixel size that produces the default 240x135 grid
        let result = compute_grid_dimensions(2400.0, 2160.0, 10, 16);
        assert_eq!(result, Some((240, 135)));
    }

    #[test]
    fn resize_retina_2x_1280x720_logical_with_10x16_font() {
        // 2x Retina: logical 1280x720 → physical 2560x1440
        // Physical: 2560 / 10 = 256, 1440 / 16 = 90
        let result = compute_grid_dimensions(2560.0, 1440.0, 10, 16);
        assert_eq!(result, Some((256, 90)));
    }

    #[test]
    fn resize_retina_1_5x_1280x720_logical_with_10x16_font() {
        // 1.5x scale: logical 1280x720 → physical 1920x1080
        // Physical: 1920 / 10 = 192, 1080 / 16 = 67
        let result = compute_grid_dimensions(1920.0, 1080.0, 10, 16);
        assert_eq!(result, Some((192, 67)));
    }
}
