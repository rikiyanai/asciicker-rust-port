//! What the interface shows at the moment, and where its sliding parts are.

use std::time::Duration;

use bevy::prelude::*;

/// Input sets the switches; the widgets read them and move the sliding parts.
#[derive(Resource, Debug, Clone)]
pub struct UiState {
    pub show_inventory: bool,
    pub show_minimap: bool,
    /// Whether to show what only fingers need.
    pub has_touch: bool,
    /// Hides the local player, the bars and the minimap.
    pub clean_view: bool,
    /// Camera, light and water as text.
    pub show_camera_text: bool,
    pub show_player_list: bool,
    /// Whether the buttons in the upper corners are there. Off while a menu is open.
    pub show_buttons: bool,
    pub is_menu_open: bool,
    /// The talk box of the local player is open.
    pub is_talking: bool,

    /// Row of the inventory that has the focus.
    pub inventory_focus: usize,
    /// Item within reach that has the focus of the gamepad.
    pub pickup_focus: Option<usize>,

    /// Cells that sliding parts move in this frame.
    pub slide_steps: i32,
    /// 0 with the corner buttons hidden to [`UiState::BUTTONS_SHOWN`].
    pub bars_pos: i32,
    /// 0 with the inventory closed to [`UiState::INVENTORY_WIDTH`].
    pub scene_shift: i32,
}

impl UiState {
    pub const BUTTONS_SHOWN: i32 = 7;
    pub const INVENTORY_WIDTH: i32 = 39;
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            show_inventory: false,
            show_minimap: true,
            has_touch: false,
            clean_view: false,
            show_camera_text: false,
            show_player_list: false,
            show_buttons: true,
            is_menu_open: false,
            is_talking: false,
            inventory_focus: 0,
            pickup_focus: None,
            slide_steps: 1,
            bars_pos: Self::BUTTONS_SHOWN,
            scene_shift: 0,
        }
    }
}

pub(super) fn update_slide_steps(time: Res<Time>, mut ui: ResMut<UiState>) {
    ui.slide_steps = slide_steps(time.delta());
}

/// Open or close the inventory. The scene makes room for it.
pub(super) fn slide_scene(mut ui: ResMut<UiState>) {
    let steps = if ui.show_inventory {
        ui.slide_steps
    } else {
        -ui.slide_steps
    };
    ui.scene_shift = (ui.scene_shift + steps).clamp(0, UiState::INVENTORY_WIDTH);
}

/// About 120 cells per second. Frames of more than half a second are stalls.
fn slide_steps(delta: Duration) -> i32 {
    let us = delta.as_micros();
    if us > 500_000 {
        1
    } else {
        1 + us as i32 / 8264
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_slide_at_the_same_speed_at_any_frame_rate() {
        let steps = [1, 8_263, 16_667, 500_000, 500_001].map(Duration::from_micros);
        assert_eq!(steps.map(slide_steps), [1, 1, 3, 61, 1]);
    }
}
