//! Game state machine: MainMenu/Loading/Playing FSM using Bevy States.
//!
//! Bevy's `States` derive provides OnEnter/OnExit
//! schedules and `in_state()` run conditions.

use bevy::prelude::*;

use crate::maps::MapStatus;
use crate::ui::{Font1, FontSkin, UiCells};

// ---------------------------------------------------------------------------
// GameState
// ---------------------------------------------------------------------------

/// Top-level game state controlling system execution flow.
///
/// Bevy's `States` derive enables `in_state(GameState::Playing)` run conditions
/// and `OnEnter`/`OnExit` schedules for each variant.
///
/// Flow: MainMenu -> Loading -> Playing
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum GameState {
    /// Startup state: main menu is displayed, gameplay systems are idle.
    #[default]
    MainMenu,
    /// Asset loading in progress (terrain assembly, mesh registry).
    Loading,
    /// Active gameplay: all systems running.
    Playing,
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

/// The word LOADING above ten points, which turn gold with the progress.
pub fn render_loading_screen(mut cells: ResMut<UiCells>, status: Res<MapStatus>, font: Res<Font1>) {
    const POINTS: usize = 10;
    let gold = (status.progress() * POINTS as f32).round() as usize;
    let y = cells.height() / 2;
    let x = (cells.width() - Font1::size("LOADING")[0]) / 2;
    font.paint(&mut cells, x, y, "LOADING", FontSkin::Pink);
    let [step, _] = Font1::size(".");
    let first = (cells.width() - step * POINTS as i32) / 2;
    for point in 0..POINTS {
        let skin = if point < gold {
            FontSkin::Gold
        } else {
            FontSkin::Grey
        };
        font.paint(&mut cells, first + step * point as i32, y - 6, ".", skin);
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
        let states = [GameState::MainMenu, GameState::Loading, GameState::Playing];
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
