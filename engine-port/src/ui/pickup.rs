//! The strip with the items within reach, ported from C++
//! `authoritative_world_item_pickup_strip.cpp`.

use bevy::prelude::*;

use super::cells::{Blit, UiCells, color::*};
use super::data::{ConnectionState, PickupItem, PickupItems};
use super::{UiSet, UiState};
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use crate::render::types::AnsiCell;

/// The keys 1 to 9 pick up an item.
const MAX_ITEMS: usize = 9;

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

    /// The item at a cell.
    pub fn item_at(&self, [x, y]: [i32; 2]) -> Option<usize> {
        let [bottom, top] = self.rows;
        let is_between = |edges: &[i32]| edges[0] < x && x < edges[1];
        (bottom < y && y < top)
            .then(|| self.edges.windows(2).position(is_between))
            .flatten()
    }

    /// Whether a cell belongs to the strip or its lines.
    pub fn contains(&self, [x, y]: [i32; 2]) -> bool {
        let [bottom, top] = self.rows;
        let is_inside = |edges: &[i32]| edges[0] <= x && x <= edges[1];
        (bottom..=top).contains(&y) && self.edges.windows(2).any(is_inside)
    }
}

/// Draw as many of the pictures as fit beside the inventory. `focus` marks an item.
pub fn paint(
    cells: &mut UiCells,
    scene_shift: i32,
    pictures: &[&SpriteAtlas],
    focus: Option<usize>,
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

    let middle = cells.height() / 2 - 2;
    let top = middle - (middle - height) / 2;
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
    *strip = paint(&mut cells, ui.scene_shift, &pictures, ui.pickup_focus);
    let last = strip.len().checked_sub(1);
    ui.pickup_focus = ui.pickup_focus.min(last);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_belong_to_the_items_drawn_there() {
        let strip = PickupStrip {
            edges: vec![10, 14, 20],
            rows: [5, 9],
        };
        assert_eq!(strip.item_at([11, 6]), Some(0));
        assert_eq!(strip.item_at([19, 8]), Some(1));
        assert_eq!(strip.item_at([14, 8]), None);
        assert_eq!(strip.item_at([15, 9]), None);
        assert!(strip.contains([14, 9]) && strip.contains([20, 5]));
        assert!(!strip.contains([21, 5]) && !strip.contains([20, 4]));
        assert!(!PickupStrip::default().contains([0, 0]));
    }
}
