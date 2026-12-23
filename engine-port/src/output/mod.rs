pub mod ascii_cell_grid;
pub mod capture;
pub mod gpu_plugin;
pub mod gpu_types;
pub mod replay;
pub mod test_pattern;

use bevy::prelude::*;

use ascii_cell_grid::AsciiCellGrid;
use capture::{VisualCaptureConfig, VisualCaptureState, visual_capture_system};
use replay::{
    ReplayHarnessConfig, ReplayHarnessState, baseline_apply_replay_system,
    baseline_auto_start_system, baseline_capture_system, baseline_load_trace_system,
    baseline_orbit_trigger_system, baseline_variant_overlay_system,
};

use crate::game::weather::weather_composite_system;
use crate::render::pipeline::render_pipeline_system;

/// The grid of cells that the game draws, and its capture and replay.
/// [`crate::window`] and [`crate::terminal`] show it.
pub struct AsciiOutputPlugin;

impl Plugin for AsciiOutputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AsciiCellGrid>();
        app.init_resource::<VisualCaptureConfig>();
        app.init_resource::<VisualCaptureState>();
        app.init_resource::<ReplayHarnessConfig>();
        app.init_resource::<ReplayHarnessState>();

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
        app.add_systems(Update, test_pattern::test_pattern_system);
    }
}
