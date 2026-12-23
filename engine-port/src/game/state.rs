//! Game state machine: Loading/Playing/Paused FSM using Bevy States.
//!
//! Bevy's `States` derive provides OnEnter/OnExit
//! schedules and `in_state()` run conditions.

use bevy::prelude::*;

use crate::maps::MapStatus;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::font::{Font1, FontSkin};

// ---------------------------------------------------------------------------
// GameState
// ---------------------------------------------------------------------------

/// Top-level game state controlling system execution flow.
///
/// Bevy's `States` derive enables `in_state(GameState::Playing)` run conditions
/// and `OnEnter`/`OnExit` schedules for each variant.
///
/// Flow: MainMenu -> Loading -> Playing <-> Paused
///       Any state + Escape -> MainMenu (fallback for stuck states like Dead)
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum GameState {
    /// Startup state: main menu is displayed, gameplay systems are idle.
    #[default]
    MainMenu,
    /// Asset loading in progress (terrain assembly, mesh registry).
    Loading,
    /// Active gameplay: all systems running.
    Playing,
    /// Gameplay paused: physics/character frozen, render still active.
    Paused,
}

// ---------------------------------------------------------------------------
// Transition systems
// ---------------------------------------------------------------------------

/// Start playing when the map is there, or go back to the menu if it cannot be loaded.
pub fn check_loading_complete(
    status: Res<MapStatus>,
    mut next_state: ResMut<NextState<GameState>>,
) {
    match *status {
        MapStatus::Ready => next_state.set(GameState::Playing),
        MapStatus::Failed(_) => next_state.set(GameState::MainMenu),
        MapStatus::Nothing | MapStatus::Loading(_) => {}
    }
}

/// Log entering gameplay state.
pub fn on_enter_playing() {
    info!("Entering Playing state: all gameplay systems active");
}

/// Toggle between Playing and Paused on Escape key.
///
/// P7-050 FIX: Reads current state to toggle correctly.
/// R19-005 FIX: Escape from any non-Playing/Paused state returns to MainMenu
/// (prevents being stuck in a state with no exit, e.g., after character death).
pub fn toggle_pause(
    state: Res<State<GameState>>,
    mut next_state: ResMut<NextState<GameState>>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        match state.get() {
            GameState::Playing => {
                next_state.set(GameState::Paused);
                info!("Pausing game");
            }
            GameState::Paused => {
                next_state.set(GameState::Playing);
                info!("Resuming game");
            }
            // R19-005: Allow escape to return to MainMenu from any other state
            // (prevents being stuck — e.g., after death before respawn is implemented)
            _ => {
                next_state.set(GameState::MainMenu);
                info!("Returning to MainMenu from {:?}", state.get());
            }
        }
    }
}

/// The word LOADING above ten points, which turn gold with the progress.
pub fn render_loading_screen(
    grid: Option<ResMut<AsciiCellGrid>>,
    status: Res<MapStatus>,
    font: Option<Res<Font1>>,
) {
    let Some(mut grid) = grid else { return };
    let fallback_font = Font1::default();
    let font = font.as_deref().unwrap_or(&fallback_font);

    grid.char_indices.fill(b' ' as u16);
    grid.fg_colors.fill([0, 0, 0, 255]);
    grid.bg_colors.fill([0, 0, 0, 255]);

    const POINTS: usize = 10;
    let row = grid.height / 2;
    font.paint_centered(&mut grid, row, "LOADING", FontSkin::Pink);
    let first = grid.width.saturating_sub(POINTS as u32) / 2;
    let gold = (status.progress() * POINTS as f32).round() as usize;
    for point in 0..POINTS {
        let skin = if point < gold {
            FontSkin::Gold
        } else {
            FontSkin::Grey
        };
        font.paint_char(&mut grid, first + point as u32, row + 2, b'.', skin);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_game_state_default_is_main_menu() {
        let state = GameState::default();
        assert_eq!(state, GameState::MainMenu);
    }

    #[test]
    fn test_game_state_variants() {
        // Verify all 4 states are distinct
        let states = [
            GameState::MainMenu,
            GameState::Loading,
            GameState::Playing,
            GameState::Paused,
        ];
        for i in 0..states.len() {
            for j in (i + 1)..states.len() {
                assert_ne!(states[i], states[j]);
            }
        }
    }

    #[test]
    fn test_game_state_is_copy() {
        let state = GameState::Playing;
        let copy = state; // Copy
        assert_eq!(state, copy); // Both still valid
    }
}
