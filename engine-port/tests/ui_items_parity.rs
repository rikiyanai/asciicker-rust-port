//! Compares the inventory, the strip of items within reach and the line about the items,
//! cell by cell, with the C++ "Classic CP437" runtime.

#[path = "common/ui_recording.rs"]
mod ui_recording;

use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::render::sprite_atlas::SpriteAtlas;
use asciicker_engine::ui::data::OwnedItem;
use asciicker_engine::ui::inventory::{self, InventoryLayout};
use asciicker_engine::ui::{UiSprites, UiState, pickup};
use ui_recording::compare;

fn sprite(name: &str) -> SpriteAtlas {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sprites");
    let bytes = std::fs::read(format!("{dir}/{name}.xp")).expect(name);
    SpriteAtlas::from_xp(&parse_xp(&bytes).expect(name)).expect(name)
}

/// As in `own_items` of the recorder.
fn items(count: usize) -> Vec<OwnedItem> {
    let labels = ["normal_sword", "wolf_mountable", "UNMAPPED", "UNKNOWN"];
    let item = |i: usize| OwnedItem {
        id: 100 * i as u16 + 7,
        label: labels[i % 4].into(),
        is_equipped: i % 3 == 1 && i % 4 != 3,
        is_mount: i % 4 == 1,
        sprite: ["grid-small-sword", "grid-big-axe", "", ""][i % 4].into(),
    };
    (0..count).map(item).collect()
}

fn numbers<const N: usize>(name: &str) -> [i32; N] {
    let numbers: Vec<i32> = name.split('_').map(|v| v.parse().unwrap()).collect();
    numbers.try_into().unwrap()
}

#[test]
fn inventory_frame() {
    let sprites = UiSprites::default();
    compare("inventory_frame", |name, cells| {
        let [scene_shift, bars_pos] = numbers(name);
        let ui = UiState {
            scene_shift,
            bars_pos,
            ..Default::default()
        };
        let layout = InventoryLayout::new(cells.height(), &ui);
        inventory::frame(cells, &sprites, &layout);
    });
}

#[test]
fn inventory_list() {
    compare("inventory_list", |name, cells| {
        let [scene_shift, count, focus] = numbers(name);
        let ui = UiState {
            scene_shift,
            ..Default::default()
        };
        let layout = InventoryLayout::new(cells.height(), &ui);
        let (items, focus) = (items(count as usize), focus as usize);
        let picture = items.get(focus).map(|item| item.sprite.as_str());
        let picture = picture.filter(|name| !name.is_empty()).map(sprite);
        inventory::list(cells, &layout, &items, focus, picture.as_ref());
    });
}

#[test]
fn item_hint() {
    compare("item_hint", |name, cells| {
        let [count, focus] = numbers(name);
        inventory::hint(cells, &items(count as usize), focus as usize);
    });
}

#[test]
fn pickup_strip() {
    let names = [
        "grid-apple",
        "grid-small-sword",
        "item-shield",
        "grid-big-axe",
        "item-wine",
    ];
    let pictures = names.map(sprite);
    compare("pickup_strip", |name, cells| {
        let [scene_shift, count, focus] = numbers(name);
        let pictures: Vec<_> = pictures.iter().cycle().take(count as usize).collect();
        // C++ counts from one.
        let focus = usize::try_from(focus - 1).ok();
        pickup::paint(cells, scene_shift, &pictures, focus);
    });
}
