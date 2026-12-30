//! The strip with the items within reach, ported from C++
//! `authoritative_world_item_pickup_strip.cpp`.

use bevy::prelude::*;

use super::cells::{Blit, UiCells, color::*};
use super::data::{ConnectionState, PickupItem, PickupItems};
use super::{UiSet, UiState};
use crate::input::{UiAreas, UiTarget};
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use crate::render::types::AnsiCell;

/// The keys 1 to 9 pick up an item.
const MAX_ITEMS: usize = 9;

/// Stands over blocks that are taken back.
const PLACED: &str = "PLACED";

const HORIZONTAL: u8 = 196;
const VERTICAL: u8 = 179;
/// Corners at the left end, between items and at the right end.
const LOWER_CORNERS: [u8; 3] = [192, 193, 217];
const UPPER_CORNERS: [u8; 3] = [218, 194, 191];

pub(super) struct PickupPlugin;

impl Plugin for PickupPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PickupStrip>()
            .add_systems(PostUpdate, draw_strip.in_set(UiSet::PickupStrip));
    }
}

/// Where the strip was drawn. Without items it is nowhere.
#[derive(Resource, Debug, Clone, Default)]
pub struct PickupStrip {
    /// Columns of the lines left of, between and right of the items.
    edges: Vec<i32>,
    /// Rows of the lower and the upper line.
    rows: [i32; 2],
}

impl PickupStrip {
    /// Number of items in the strip, which may be fewer than there are within reach.
    pub fn len(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The row above the strip for a text of this width around column `x` that it would hide.
    pub fn row_beside(&self, x: i32, y: i32, width: i32) -> i32 {
        let [bottom, top] = self.rows;
        let left = x - width / 2;
        match self.edges[..] {
            [first, .., last]
                if left <= last && left + width > first && (bottom..=top).contains(&y) =>
            {
                top + 1
            }
            _ => y,
        }
    }

    /// Tells input where the items are, and the strip with its lines.
    fn mark(&self, areas: &mut UiAreas) {
        let [bottom, top] = self.rows;
        for (i, edges) in self.edges.windows(2).enumerate() {
            let (x, width) = (edges[0] + 1, edges[1] - edges[0] - 1);
            areas.add(
                UiTarget::PickupSlot(i),
                x,
                bottom + 1,
                width,
                top - bottom - 1,
            );
        }
        if let [first, .., last] = self.edges[..] {
            let size = [last - first + 1, top - bottom + 1];
            areas.add(UiTarget::PickupStrip, first, bottom, size[0], size[1]);
        }
    }
}

/// Draw as many of the pictures as fit beside the inventory. `focus` marks an item.
pub fn paint(
    cells: &mut UiCells,
    scene_shift: i32,
    pictures: &[&SpriteAtlas],
    focus: Option<usize>,
) -> PickupStrip {
    paint_above(cells, scene_shift, pictures, focus, 0)
}

fn strip_top(rows: i32, height: i32, reserved: i32) -> i32 {
    let middle = rows / 2 - 2;
    let normal = middle - (middle - height) / 2;
    // Keep a clear row above the map so its swipe hint and touch area agree.
    // On short screens do not push a pickup over the player.
    if reserved > 0 && reserved + height + 2 < middle {
        normal.max(reserved + height + 2)
    } else {
        normal
    }
}

fn paint_above(
    cells: &mut UiCells,
    scene_shift: i32,
    pictures: &[&SpriteAtlas],
    focus: Option<usize>,
    reserved: i32,
) -> PickupStrip {
    let size = |picture: &SpriteAtlas| picture.frame_size.map(|v| v as i32);
    // Width with a line after each item.
    let mut width = 0;
    let fits = |picture: &&&SpriteAtlas| {
        width += size(picture)[0] + 1;
        width < cells.width() - scene_shift
    };
    let pictures: Vec<_> = pictures.iter().take(MAX_ITEMS).take_while(fits).collect();
    if pictures.is_empty() {
        return PickupStrip::default();
    }
    let height = pictures.iter().map(|p| size(p)[1]).max().unwrap_or(0);
    let width: i32 = pictures.iter().map(|p| size(p)[0] + 1).sum();

    let top = strip_top(cells.height(), height, reserved);
    let bottom = top - height - 1;
    let mut x = scene_shift / 2 + (cells.width() - (width - 1)) / 2;
    let mut edges = vec![x];
    for picture in &pictures {
        x += size(picture)[0] + 1;
        edges.push(x);
    }

    for (i, &x) in edges.iter().enumerate() {
        let kind = match i {
            0 => 0,
            _ if i < pictures.len() => 1,
            _ => 2,
        };
        cells.put_over(x, bottom, LOWER_CORNERS[kind], BLACK, 0xF);
        for y in bottom + 1..top {
            cells.put_over(x, y, VERTICAL, BLACK, 0xF);
        }
        cells.put_over(x, top, UPPER_CORNERS[kind], BLACK, 0xF);
    }
    let focus = focus.map(|focus| focus.min(pictures.len() - 1));
    for (i, picture) in pictures.iter().enumerate() {
        let [w, h] = size(picture);
        let x = edges[i] + 1;
        if focus == Some(i) {
            let background = AnsiCell {
                fg: BLACK,
                bk: BROWN,
                gl: b' ',
                spare: 0,
            };
            cells.fill_rect(x, bottom + 1, w, height, background);
        }
        cells.blit(picture, 0, x, top - (height + h) / 2, Blit::default());
        for x in x..x + w {
            cells.put_over(x, bottom, HORIZONTAL, BLACK, 0xF);
            cells.put_over(x, top, HORIZONTAL, BLACK, 0xF);
        }
        cells.put(x + w / 2, bottom, b'1' + i as u8, WHITE, BLACK);
    }
    if let Some(focus) = focus {
        paint_focus(cells, [edges[focus], edges[focus + 1]], [bottom, top]);
    }
    PickupStrip {
        edges,
        rows: [bottom, top],
    }
}

/// Redraw the lines around an item in yellow.
fn paint_focus(cells: &mut UiCells, [left, right]: [i32; 2], [bottom, top]: [i32; 2]) {
    let mut line = |x: i32, y: i32, gl: u8| {
        if let Some(cell) = cells.cell_mut(x, y) {
            (cell.gl, cell.fg) = (gl, YELLOW);
        }
    };
    line(left, bottom, LOWER_CORNERS[0]);
    line(right, bottom, LOWER_CORNERS[2]);
    line(left, top, UPPER_CORNERS[0]);
    line(right, top, UPPER_CORNERS[2]);
    for x in left + 1..right {
        line(x, top, HORIZONTAL);
    }
    for y in bottom + 1..top {
        line(left, y, VERTICAL);
        line(right, y, VERTICAL);
    }
    for x in left + 1..right {
        if let Some(cell) = cells.cell_mut(x, bottom) {
            cell.fg = YELLOW;
        }
    }
}

fn draw_strip(
    mut cells: ResMut<UiCells>,
    mut strip: ResMut<PickupStrip>,
    mut areas: ResMut<UiAreas>,
    mut ui: ResMut<UiState>,
    connection: Res<ConnectionState>,
    items: Res<PickupItems>,
    sprites: Res<SpriteRegistry>,
) {
    if !connection.is_online || ui.is_talking {
        *strip = PickupStrip::default();
        return;
    }
    let picture = |item: &PickupItem| sprites.loaded.get(&item.sprite);
    let pictures: Vec<_> = items.0.iter().map_while(picture).collect();
    let reserved = if ui.has_touch
        && areas
            .hit([cells.width() - 1, 0], |t| t == UiTarget::Minimap)
            .is_some()
    {
        super::minimap::MAP_ROWS
    } else {
        0
    };
    *strip = paint_above(
        &mut cells,
        ui.scene_shift,
        &pictures,
        ui.pickup_focus,
        reserved,
    );
    strip.mark(&mut areas);
    let [bottom, top] = strip.rows;
    for (edges, item) in strip.edges.windows(2).zip(&items.0) {
        if item.is_placed && top - bottom > 2 {
            let middle = (edges[0] + edges[1] + 1) / 2;
            cells.label(middle - PLACED.len() as i32 / 2, top, PLACED, YELLOW, BLACK);
        }
    }
    let last = strip.len().checked_sub(1);
    ui.pickup_focus = ui.pickup_focus.min(last);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_pickups_leave_the_whole_map_swipeable() {
        for rows in [84, 86, 90] {
            for h in [8, 12, 15] {
                let map = super::super::minimap::MAP_ROWS;
                let top = strip_top(rows, h, map);
                assert!(top - h - 1 > map);
                assert!(top < rows / 2 - 2);
            }
        }
        assert_eq!(strip_top(40, 8, 20), strip_top(40, 8, 0));
    }

    #[test]
    fn a_text_goes_above_the_strip() {
        let strip = PickupStrip {
            edges: vec![10, 14, 20],
            rows: [5, 9],
        };
        assert_eq!(strip.row_beside(15, 7, 7), 10);
        assert_eq!(strip.row_beside(15, 9, 7), 10);
        assert_eq!(strip.row_beside(15, 10, 7), 10);
        assert_eq!(strip.row_beside(15, 3, 7), 3);
        assert_eq!(strip.row_beside(7, 7, 7), 10);
        assert_eq!(strip.row_beside(6, 7, 7), 7);
        assert_eq!(strip.row_beside(24, 7, 7), 7);
        assert_eq!(PickupStrip::default().row_beside(0, 0, 7), 0);
    }

    #[test]
    fn cells_belong_to_the_items_drawn_there() {
        let strip = PickupStrip {
            edges: vec![10, 14, 20],
            rows: [5, 9],
        };
        let mut areas = UiAreas::default();
        strip.mark(&mut areas);
        let item_at = |cell| areas.hit(cell, |target| matches!(target, UiTarget::PickupSlot(_)));
        assert_eq!(item_at([11, 6]), Some(UiTarget::PickupSlot(0)));
        assert_eq!(item_at([19, 8]), Some(UiTarget::PickupSlot(1)));
        assert_eq!(item_at([14, 8]), None);
        assert_eq!(item_at([15, 9]), None);
        let is_strip = |cell| {
            areas
                .hit(cell, |target| target == UiTarget::PickupStrip)
                .is_some()
        };
        assert!(is_strip([14, 9]) && is_strip([20, 5]));
        assert!(!is_strip([21, 5]) && !is_strip([20, 4]));
    }
}
