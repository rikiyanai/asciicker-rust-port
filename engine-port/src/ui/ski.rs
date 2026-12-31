//! The button that puts skis on and takes them off, for those who have no J key. It is only there
//! once a finger has touched the screen.

use bevy::prelude::*;

use super::cells::{UiCells, color::*};
use super::touch::{TouchButtons, has_touch, paint_button};
use crate::input::{Intent, Situation, UiAreas, UiTarget};

/// Columns and rows, as large as the buttons for blocks and above them.
const SIZE: [i32; 2] = [11, 5];
const AT: [i32; 2] = [1, 15];

pub(super) struct SkiPlugin;

impl Plugin for SkiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Intent>().add_systems(
            PostUpdate,
            draw_button.run_if(has_touch).in_set(TouchButtons),
        );
    }
}

fn draw_button(
    mut cells: ResMut<UiCells>,
    mut areas: ResMut<UiAreas>,
    situation: Res<Situation>,
    intent: Res<Intent>,
) {
    if situation.rides || (!situation.has_skis && situation.ski_pickup.is_none()) {
        return;
    }
    // It says what it does.
    let (text, color) = if !situation.has_skis {
        ("TAKE SKIS", DK_CYAN)
    } else if intent.ski {
        ("WALK", DK_GREY)
    } else {
        ("SKI", DK_CYAN)
    };
    paint_button(&mut cells, AT, SIZE, &[text], color);
    areas.add(UiTarget::SkiButton, AT[0], AT[1], SIZE[0], SIZE[1]);
}
