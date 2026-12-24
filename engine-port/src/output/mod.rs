pub mod ascii_cell_grid;
pub mod capture;
pub mod cp437;
pub mod glyph_atlas;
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

use crate::actors::follow_local_player;
use crate::render::debug_cells::RenderDebugGrid;
use crate::system_sets::CharacterSet;
use crate::ui::UiSet;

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
        let world = app.world();
        if world.resource::<VisualCaptureConfig>().enabled()
            || world.resource::<ReplayHarnessConfig>().enabled()
        {
            app.init_resource::<RenderDebugGrid>();
        }

        app.add_systems(
            Update,
            (
                baseline_load_trace_system,
                baseline_auto_start_system,
                baseline_orbit_trigger_system,
                visual_capture_system,
            ),
        );
        app.add_systems(
            PostUpdate,
            (
                baseline_apply_replay_system
                    .after(follow_local_player)
                    .before(CharacterSet::SpritePush),
                (baseline_variant_overlay_system, baseline_capture_system)
                    .chain()
                    .after(UiSet::Present),
            ),
        );
        #[cfg(feature = "test_pattern")]
        app.add_systems(Update, test_pattern::test_pattern_system);
    }
}
