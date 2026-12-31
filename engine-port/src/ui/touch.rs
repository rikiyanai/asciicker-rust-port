//! Buttons for those who have no keys: they place blocks and take them, and show the way to the
//! nearest ones. They are only there once a finger has touched the screen.

use bevy::prelude::*;

use super::cells::{UiCells, color::*};
use super::data::LocalVitals;
use super::{UiSet, UiState};
use crate::actors::items::WorldItems;
use crate::input::{Situation, UiAreas, UiTarget};
use crate::render::camera::GameCamera;
use asciicker_sim::catalog;

/// Columns and rows, 88 by 40 points on a phone.
const SIZE: [i32; 2] = [11, 5];
/// Above the lines of text in the lower left corner, one over the other.
const PLACE_AT: [i32; 2] = [1, 3];
const TAKE_AT: [i32; 2] = [1, 9];

const FULL_BLOCK: u8 = 219;
/// To the right, up, to the left and down.
const ARROWS: [u8; 4] = [26, 24, 27, 25];
/// Blocks farther away than this are not pointed to.
const FAR: f32 = 160.0;
/// Free rows below and above the pointer, for the minimap and the bars.
const ROWS_BESIDE: [i32; 2] = [22, 10];

pub(super) struct TouchPlugin;

/// Buttons and pointers that stand on the world and go away while something covers it.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct TouchButtons;

impl Plugin for TouchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Situation>()
            .init_resource::<WorldItems>()
            .add_systems(
                PostUpdate,
                (draw_buttons.run_if(has_touch), point_to_blocks).in_set(TouchButtons),
            )
            .configure_sets(
                PostUpdate,
                TouchButtons
                    .after(UiSet::PickupStrip)
                    .before(UiSet::InventoryList)
                    .run_if(in_state(crate::game::state::GameState::Playing))
                    .run_if(|ui: Res<UiState>| {
                        !ui.show_inventory && !ui.is_talking && !ui.clean_view
                    }),
            );
    }
}

pub(super) fn has_touch(ui: Res<UiState>) -> bool {
    ui.has_touch
}

/// A plain area with a line of another color below it and text in its middle.
pub fn paint_button(
    cells: &mut UiCells,
    [left, bottom]: [i32; 2],
    [width, height]: [i32; 2],
    lines: &[&str],
    color: u8,
) {
    for y in 0..height {
        for x in 0..width {
            let fg = if y == 0 { BLACK } else { color };
            cells.put(left + x, bottom + y, FULL_BLOCK, fg, color);
        }
    }
    let above = (height - 1 - lines.len() as i32) / 2;
    for (i, line) in lines.iter().enumerate() {
        let x = left + (width - line.len() as i32) / 2;
        cells.label(
            x,
            bottom + height - 1 - above - i as i32,
            line,
            WHITE,
            color,
        );
    }
}

fn draw_buttons(mut cells: ResMut<UiCells>, mut areas: ResMut<UiAreas>, situation: Res<Situation>) {
    let mut button = |target, at: [i32; 2], lines: &[&str], color| {
        paint_button(&mut cells, at, SIZE, lines, color);
        areas.add(target, at[0], at[1], SIZE[0], SIZE[1]);
    };
    if situation.carries_block {
        let count = format!("{} LEFT", situation.blocks);
        let (text, color) = match (situation.placeable, situation.has_room) {
            (true, true) => ("PLACE", DK_GREEN),
            (true, false) => ("NO ROOM", DK_GREY),
            (false, _) => ("HOLD BLOCK", DK_GREEN),
        };
        button(UiTarget::PlaceButton, PLACE_AT, &[text, &count], color);
    }
    if let Some((_, stands)) = situation.block_in_reach {
        let text = if stands { "TAKE BACK" } else { "TAKE BLOCK" };
        button(UiTarget::TakeButton, TAKE_AT, &[text], DK_BLUE);
    }
}

/// Keep guiding touch players until the nearest block can actually be taken.
fn point_to_blocks(
    ui: Res<UiState>,
    mut cells: ResMut<UiCells>,
    situation: Res<Situation>,
    items: Res<WorldItems>,
    local: Res<LocalVitals>,
    camera: Res<GameCamera>,
) {
    if situation.carries_block || camera.planet.is_some() {
        return;
    }
    let is_block = |id| catalog::item(id).is_some_and(|item| item.block.is_some());
    let lying = items.0.iter().filter(|item| !item.is_placed);
    let blocks = lying.filter(|item| is_block(item.definition));
    let ways = blocks.map(|item| {
        let way = [0, 1].map(|i| item.pos[i] - local.pos[i]);
        (way, way[0].hypot(way[1]), item.pos)
    });
    let Some((way, distance, pos)) = ways.min_by(|a, b| a.1.total_cmp(&b.1)) else {
        return;
    };
    let size = [cells.width(), cells.height()];
    let is_seen = camera
        .project_to_cell(pos)
        .is_some_and(|at| (0..2).all(|i| (0..size[i]).contains(&at[i])));
    if distance > FAR || situation.block_in_reach.is_some() || (is_seen && !ui.has_touch) {
        return;
    }
    let (gl, at) = pointer(way, camera.yaw, size);
    let text = if is_seen {
        format!(" MOVE CLOSER {distance:.0} ")
    } else {
        format!(" BLOCKS {distance:.0} ")
    };
    let left = (at[0] - text.len() as i32 / 2).clamp(1, (size[0] - text.len() as i32 - 2).max(1));
    cells.put(left, at[1], gl, YELLOW, BLACK);
    cells.label(left + 1, at[1], text, YELLOW, BLACK);
}

/// An arrow for a way in the world, and the cell near the edge of the view where that leads out.
fn pointer(way: [f32; 2], yaw: f32, [width, height]: [i32; 2]) -> (u8, [i32; 2]) {
    let (sin, cos) = yaw.to_radians().sin_cos();
    let right = way[0] * cos + way[1] * sin;
    // The ground is seen from above at an angle, so that ways up the screen look half as long.
    let up = (way[1] * cos - way[0] * sin) / 2.0;
    let arrow = match right.abs() > up.abs() {
        true if right > 0.0 => 0,
        true => 2,
        false if up > 0.0 => 1,
        false => 3,
    };
    let [low, high] = [ROWS_BESIDE[0], height - 1 - ROWS_BESIDE[1]];
    let middle = [width / 2, height / 2];
    let room = [
        (width / 2 - 1) as f32,
        if up > 0.0 {
            high - middle[1]
        } else {
            middle[1] - low
        }
        .max(1) as f32,
    ];
    let scale = (room[0] / right.abs().max(1e-3)).min(room[1] / up.abs().max(1e-3));
    let at = [right, up].map(|v| (v * scale).round() as i32);
    (ARROWS[arrow], [middle[0] + at[0], middle[1] + at[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_at_the_side_where_the_blocks_are() {
        let phone = [48, 84];
        assert_eq!(pointer([30.0, 0.0], 0.0, phone), (26, [47, 42]));
        assert_eq!(pointer([-30.0, 0.0], 0.0, phone), (27, [1, 42]));
        assert_eq!(pointer([0.0, 80.0], 0.0, phone), (24, [24, 73]));
        assert_eq!(pointer([0.0, -80.0], 0.0, phone), (25, [24, 22]));
        // Who looks to the west has the north on the right.
        assert_eq!(pointer([0.0, 30.0], 90.0, phone).0, 26);
    }
}
