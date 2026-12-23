//! The inventory: a panel that slides in from the left with the items of the player, and
//! a line about them while it is closed.

use bevy::prelude::*;

use super::cells::{Blit, Clip, Rect, UiCells, color::*};
use super::data::{ConnectionState, OwnedItem, OwnedItems, PickupItems};
use super::{UiSet, UiSprites, UiState};
use crate::input::{UiAreas, UiTarget};
use crate::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use crate::render::types::AnsiCell;

/// Most items that are listed at a time.
const MAX_ROWS: usize = 6;
/// Width inside of the frame.
const INNER_WIDTH: i32 = UiState::INVENTORY_WIDTH - 2;

pub(super) struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        let is_online = |connection: Res<ConnectionState>| connection.is_online;
        app.add_systems(
            Update,
            request_sprites
                .run_if(resource_changed::<OwnedItems>.or(resource_changed::<PickupItems>)),
        )
        .add_systems(
            PostUpdate,
            (
                draw_frame
                    .in_set(UiSet::InventoryFrame)
                    .run_if(|ui: Res<UiState>| ui.scene_shift > 0),
                draw_list
                    .in_set(UiSet::InventoryList)
                    .run_if(is_online)
                    .run_if(|ui: Res<UiState>| ui.show_inventory),
                draw_hint
                    .in_set(UiSet::ItemHint)
                    .run_if(is_online)
                    .run_if(|ui: Res<UiState>| !ui.show_inventory),
            ),
        );
    }
}

/// Load the pictures of the items that can be seen.
fn request_sprites(
    owned: Res<OwnedItems>,
    pickup: Res<PickupItems>,
    registry: Option<ResMut<SpriteRegistry>>,
    asset_server: Option<Res<AssetServer>>,
) {
    let (Some(mut registry), Some(asset_server)) = (registry, asset_server) else {
        return;
    };
    let owned = owned.0.iter().map(|item| &item.sprite);
    let names = owned.chain(pickup.0.iter().map(|item| &item.sprite));
    for name in names.filter(|name| !name.is_empty()) {
        registry.request(name, &asset_server);
    }
}

/// Where the panel is.
#[derive(Debug, Clone, Copy)]
pub struct InventoryLayout {
    pub x: i32,
    pub y: i32,
    pub height: i32,
    /// How often the three rows of the frame that can be repeated are drawn.
    repeats: [i32; 3],
}

impl InventoryLayout {
    const MIN_HEIGHT: i32 = 35;
    const MAX_HEIGHT: i32 = 93;

    /// The place of the panel in a grid of `grid_height` rows.
    pub fn new(grid_height: i32, ui: &UiState) -> Self {
        // Below the corner buttons.
        let room = grid_height - 4 - (ui.bars_pos - 5).max(0);
        let height = room.clamp(Self::MIN_HEIGHT, Self::MAX_HEIGHT);
        let extra = height - Self::MIN_HEIGHT;
        Self {
            x: ui.scene_shift - UiState::INVENTORY_WIDTH,
            y: (room - height) / 2,
            height,
            repeats: [2, 1, 0].map(|i| 1 + (extra + i) / 3),
        }
    }

    /// Tells input where the panel and its rows are.
    fn mark(&self, areas: &mut UiAreas, items: usize, focus: usize) {
        for (y, row) in (self.list_y()..).zip(visible_rows(items, focus)) {
            areas.add(UiTarget::InventoryRow(row), self.x + 1, y, INNER_WIDTH, 1);
        }
        let width = UiState::INVENTORY_WIDTH;
        areas.add(UiTarget::InventoryPanel, self.x, self.y, width, self.height);
    }

    fn list_y(&self) -> i32 {
        self.y + 8
    }
}

/// The items that are listed: those around the focus.
fn visible_rows(items: usize, focus: usize) -> std::ops::Range<usize> {
    let count = items.min(MAX_ROWS);
    let start = focus.saturating_sub(count / 2).min(items - count);
    start..start + count
}

/// The empty panel.
pub fn frame(cells: &mut UiCells, sprites: &UiSprites, layout: &InventoryLayout) {
    let mut y = layout.y;
    let mut part = |y0: i32, y1: i32| {
        let clip = Clip::Source(Rect {
            x0: 0,
            y0,
            x1: UiState::INVENTORY_WIDTH,
            y1,
        });
        let how = Blit { clip, ..default() };
        cells.blit(&sprites.inventory, 0, layout.x, y, how);
        y += y1 - y0;
    };
    // Fixed parts of eight rows with a repeated row between them.
    for (i, repeats) in (0..).zip(layout.repeats) {
        part(9 * i, 9 * i + 8);
        for _ in 0..repeats {
            part(9 * i + 8, 9 * i + 9);
        }
    }
    part(27, 35);
}

/// The items in the panel. `picture` is that of the item with the focus.
pub fn list(
    cells: &mut UiCells,
    layout: &InventoryLayout,
    items: &[OwnedItem],
    focus: usize,
    picture: Option<&SpriteAtlas>,
) {
    let blank = |fg: u8, bk: u8| AnsiCell {
        fg,
        bk,
        gl: b' ',
        spare: 0,
    };
    let (x, y, height) = (layout.x + 1, layout.y, layout.height);
    let title = format!("AUTH INVENTORY {}", items.len());
    cells.fill_rect(x, y + 1, INNER_WIDTH, height - 2, blank(LT_GREY, DK_GREY));
    cells.mini_text(x, y + 1, title, LT_CYAN, BLACK, INNER_WIDTH);

    if let Some(item) = items.get(focus) {
        let y = y + 3;
        cells.fill_rect(x, y, INNER_WIDTH, 4, blank(LT_GREY, BLACK));
        if let Some(picture) = picture {
            let clip = Clip::Target(Rect {
                x0: x,
                y0: y,
                x1: x + INNER_WIDTH - 1,
                y1: layout.y + height - 2,
            });
            cells.blit(picture, 0, x, y, Blit { clip, ..default() });
        }
        let equipped = if item.is_equipped { " *EQUIPPED*" } else { "" };
        let name = format!("SEL {focus}:{} {}{equipped}", item.id, item.label);
        cells.mini_text(x + 8, y, name, WHITE, BLACK, INNER_WIDTH - 8);
        let action = if item.is_equipped && item.is_mount {
            "U DISMOUNT  0/Y DROP  ARROWS SELECT"
        } else {
            "U EQUIP/USE  0/Y DROP  ARROWS SELECT"
        };
        cells.mini_text(x + 8, y + 1, action, LT_CYAN, BLACK, INNER_WIDTH - 8);

        let rows = visible_rows(items.len(), focus);
        for (y, i) in (layout.list_y()..).zip(rows.clone()) {
            let item = &items[i];
            let (mark, fg, bk) = if i == focus {
                ('>', BLACK, YELLOW)
            } else {
                (' ', WHITE, BLACK)
            };
            let state = if item.is_equipped {
                "EQUIPPED"
            } else {
                "READY"
            };
            let (id, label) = (item.id, &item.label);
            let line = format!("{mark} {:02}  {id:05}  {label:<8} {state}", i + 1);
            cells.fill_rect(x, y, INNER_WIDTH, 1, blank(fg, bk));
            cells.mini_text(x + 1, y, line, fg, bk, INNER_WIDTH - 2);
        }
        if rows.len() < items.len() {
            let shown = format!("SHOWING {}-{} OF {}", rows.start + 1, rows.end, items.len());
            let y = layout.y + height - 4;
            cells.mini_text(x, y, shown, LT_CYAN, BLACK, INNER_WIDTH);
        }
    } else {
        let y = layout.list_y();
        cells.fill_rect(x, y, INNER_WIDTH, height - 12, blank(WHITE, BLACK));
        let text = "NO AUTH ITEMS OWNED";
        cells.mini_text(x + 1, y + 1, text, WHITE, BLACK, INNER_WIDTH - 2);
    }
    let text = "OWNED ITEMS ARE AUTHORITATIVE";
    cells.mini_text(x, y + height - 3, text, LT_CYAN, BLACK, INNER_WIDTH);
}

/// The line about the items while the panel is closed.
pub fn hint(cells: &mut UiCells, items: &[OwnedItem], focus: usize) {
    let focus = focus.min(items.len().saturating_sub(1));
    if let Some(item) = items.get(focus) {
        let (count, label) = (items.len(), &item.label);
        let text = format!("AUTH ITEMS {count}  {label}  B/I INVENTORY");
        cells.mini_text(1, 1, text, LT_CYAN, BLACK, cells.width() - 2);
    }
}

fn draw_frame(mut cells: ResMut<UiCells>, sprites: Res<UiSprites>, ui: Res<UiState>) {
    let layout = InventoryLayout::new(cells.height(), &ui);
    frame(&mut cells, &sprites, &layout);
}

fn draw_list(
    mut cells: ResMut<UiCells>,
    mut ui: ResMut<UiState>,
    mut areas: ResMut<UiAreas>,
    items: Res<OwnedItems>,
    sprites: Res<SpriteRegistry>,
) {
    let focus = ui.inventory_focus.min(items.0.len().saturating_sub(1));
    ui.inventory_focus = focus;
    let layout = InventoryLayout::new(cells.height(), &ui);
    layout.mark(&mut areas, items.0.len(), focus);
    let item = items.0.get(focus);
    let picture = item.and_then(|item| sprites.loaded.get(&item.sprite));
    list(&mut cells, &layout, &items.0, focus, picture);
}

fn draw_hint(mut cells: ResMut<UiCells>, ui: Res<UiState>, items: Res<OwnedItems>) {
    hint(&mut cells, &items.0, ui.inventory_focus);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_belong_to_the_items_listed_there() {
        let ui = UiState {
            scene_shift: UiState::INVENTORY_WIDTH,
            ..default()
        };
        let layout = InventoryLayout::new(90, &ui);
        assert_eq!((layout.x, layout.y, layout.height), (0, 0, 84));
        let row_at = |cell, items, focus| {
            let mut areas = UiAreas::default();
            layout.mark(&mut areas, items, focus);
            areas.hit(cell, |target| matches!(target, UiTarget::InventoryRow(_)))
        };
        assert_eq!(row_at([1, 8], 10, 5), Some(UiTarget::InventoryRow(2)));
        assert_eq!(row_at([37, 13], 10, 5), Some(UiTarget::InventoryRow(7)));
        assert_eq!(row_at([37, 14], 10, 5), None);
        assert_eq!(row_at([38, 13], 10, 5), None);
        assert_eq!(row_at([5, 7], 10, 5), None);
        assert_eq!(row_at([5, 10], 2, 0), None);
        assert_eq!(visible_rows(10, 0), 0..6);
        assert_eq!(visible_rows(10, 9), 4..10);
        assert_eq!(visible_rows(0, 0), 0..0);
    }
}
