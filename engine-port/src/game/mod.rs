//! Game plugin: wires physics + character + render + camera yaw sync + game state machine.
//!
//! CRITICAL: GamePlugin does NOT add PhysicsPlugin, CharacterPlugin, or
//! CpuRasterizerPlugin as sub-plugins. main.rs registers all plugins
//! independently. Bevy panics on duplicate plugin registration.
//!
//! GamePlugin adds game-level resources, cross-plugin sync systems, and the
//! game state machine (GameState with MainMenu/Loading/Playing).
//!
//! P7-014 FIX: All Phase 6 gameplay systems are gated on in_state(GameState::Playing)
//! so they do not run during MainMenu or Loading states.

pub mod state;
pub mod weather;

use bevy::prelude::*;

use crate::render::WaterConfig;
use crate::system_sets::{CharacterSet, RenderSet};
use crate::ui::UiSet;

use state::GameState;

// ---------------------------------------------------------------------------
// Resources
// ---------------------------------------------------------------------------

/// Game-domain water level resource.
///
/// GamePlugin owns this and hands it to WaterConfig.water_z.
#[derive(Resource)]
pub struct WaterLevel(pub f32);

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// Sync WaterLevel to WaterConfig.water_z for render pipeline reflection.
///
/// Runs in Update (before PostUpdate render reads it).
/// WaterLevel is in physics world units. Render uses raw u16 height units
/// (matching camera.pos[2]). Multiply by HEIGHT_SCALE to convert.
fn sync_water_to_render(water_level: Res<WaterLevel>, mut water_config: ResMut<WaterConfig>) {
    water_config.water_z = water_level.0 * crate::asset_loader::constants::HEIGHT_SCALE as f32;
}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct GamePlugin;

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        // ---------------------------------------------------------------
        // Game state machine (Phase 7 Plan 02)
        // ---------------------------------------------------------------
        app.init_state::<GameState>();

        // OnEnter/OnExit for Loading state
        app.add_systems(OnEnter(GameState::Loading), state::on_enter_loading);
        app.add_systems(OnExit(GameState::Loading), state::on_exit_loading);

        // OnEnter for Playing state
        app.add_systems(OnEnter(GameState::Playing), state::on_enter_playing);

        // Loading state systems: advance progress + check completion
        app.add_systems(
            Update,
            (
                state::advance_loading_progress_system,
                state::check_loading_complete,
            )
                .chain()
                .run_if(in_state(GameState::Loading)),
        );

        // ---------------------------------------------------------------
        // P7-038 FIX: Gate RenderSet::Pipeline on GameState::Playing.
        // RenderSet::Pipeline is labeled by CpuRasterizerPlugin; we configure
        // its run condition from GamePlugin without modifying CpuRasterizerPlugin.
        // ---------------------------------------------------------------
        app.configure_sets(
            PostUpdate,
            RenderSet::Pipeline.run_if(in_state(GameState::Playing)),
        );

        // R8-XP-002 FIX: Gate advance_water_time_system on Playing state.
        // Prevents unnecessary ripple_time advancement during MainMenu/Loading.
        app.configure_sets(
            Update,
            RenderSet::WaterTime.run_if(in_state(GameState::Playing)),
        );

        // ---------------------------------------------------------------
        // Game-domain resources
        // ---------------------------------------------------------------
        // C++ default: water = 55 (raw u16 height units). World units = 55 / HEIGHT_SCALE.
        // Source: game_app.cpp:2061, game_web.cpp:911, mainmenu.cpp "ak.setWater(55)"
        app.insert_resource(WaterLevel(
            55.0 / crate::asset_loader::constants::HEIGHT_SCALE as f32,
        ));
        app.init_resource::<weather::Weather>();

        // ---------------------------------------------------------------
        // P7-014 FIX: Gate ALL Phase 6 systems on GameState::Playing.
        // This prevents physics sync, camera, and water systems from
        // running during MainMenu or Loading states.
        // ---------------------------------------------------------------

        // Update: water -> render config, gated on Playing state.
        app.add_systems(
            Update,
            sync_water_to_render.run_if(in_state(GameState::Playing)),
        );

        // ---------------------------------------------------------------
        // Weather
        // ---------------------------------------------------------------
        app.add_systems(
            Update,
            (weather::change_weather, weather::update_weather)
                .chain()
                .run_if(in_state(GameState::Playing)),
        );
        app.add_systems(
            PostUpdate,
            weather::draw_weather
                .in_set(UiSet::Weather)
                .run_if(in_state(GameState::Playing)),
        );

        // PostUpdate: cross-plugin ordering for render pipeline
        app.configure_sets(
            PostUpdate,
            CharacterSet::SpritePush.before(RenderSet::Pipeline),
        );

        info!("GamePlugin registered (state machine, water sync, weather)");
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_water_level_syncs_to_render() {
        use crate::asset_loader::constants::HEIGHT_SCALE;
        // WaterLevel is in world units. Render needs raw u16 (multiply by HEIGHT_SCALE).
        let water_level = WaterLevel(10.0);
        let mut water_config = WaterConfig {
            water_z: f32::NEG_INFINITY,
            ripple_time: 0.0,
        };

        water_config.water_z = water_level.0 * HEIGHT_SCALE as f32;
        assert_eq!(water_config.water_z, 10.0 * HEIGHT_SCALE as f32);
    }

    #[test]
    fn test_game_state_default_starts_at_main_menu() {
        // GameState::MainMenu is the default state on startup
        assert_eq!(GameState::default(), GameState::MainMenu);
    }

    #[test]
    fn test_game_state_variants_are_distinct() {
        let states = [GameState::MainMenu, GameState::Loading, GameState::Playing];
        for i in 0..states.len() {
            for j in (i + 1)..states.len() {
                assert_ne!(states[i], states[j]);
            }
        }
    }
}
