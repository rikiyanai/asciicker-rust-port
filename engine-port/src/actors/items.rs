//! Items lying in the world, placed blocks, and the preview of the block about to be placed, which
//! looks as it will stand. In C++ the preview is the sprite.
//! Ported from C++ `authoritative_world_item_appearance.cpp`.

use asciicker_sim::catalog;
use bevy::prelude::*;

use crate::render::camera::GameCamera;
use crate::render::effects::project_to_cell;
use crate::render::pipeline::PlacedMeshes;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};

const FRAME_US: u128 = 100_000;

/// The items that belong to nobody.
#[derive(Resource, Default)]
pub struct WorldItems(pub Vec<WorldItem>);

/// The place where the block in hand would go, if it can go there.
#[derive(Resource, Default)]
pub struct HeldPreview(pub Option<WorldItem>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldItem {
    pub id: u16,
    /// Its id in the catalog.
    pub definition: u16,
    /// Its look, see `catalog::Item::look`.
    pub style: u16,
    pub pos: [f32; 3],
    /// Stands as a solid block, instead of lying around.
    pub is_placed: bool,
    /// Quarter turns of a block, counterclockwise.
    pub turn: u8,
}

/// Cells around the preview that can be tapped to place the block.
const TAP_REACH: i32 = 4;

impl HeldPreview {
    /// First and last cell of the area that can be tapped, on a grid of this size.
    pub fn tap_area(&self, camera: &GameCamera, size: [i32; 2]) -> Option<[[i32; 2]; 2]> {
        let [x, y, _] = project_to_cell(camera, self.0?.pos)?;
        let is_on_screen = (0..size[0]).contains(&x) && (0..size[1]).contains(&y);
        is_on_screen.then(|| {
            [
                [x, y].map(|v| (v - TAP_REACH).max(0)),
                [(x, size[0]), (y, size[1])].map(|(v, end)| (v + TAP_REACH).min(end - 1)),
            ]
        })
    }
}

/// Queue items as sprites and placed blocks as meshes.
pub fn show_items(
    items: Res<WorldItems>,
    preview: Res<HeldPreview>,
    time: Res<Time>,
    sprites: Res<SpriteRegistry>,
    mut queue: ResMut<SpriteQueue>,
    mut placed: ResMut<PlacedMeshes>,
) {
    placed.0.clear();
    let step = (time.elapsed().as_micros() / FRAME_US) as usize;
    let lying = items.0.iter().map(|item| (item, false));
    for (item, is_preview) in lying.chain(preview.0.iter().map(|item| (item, true))) {
        let Some(definition) = catalog::item(item.definition) else {
            continue;
        };
        let look = definition.look(item.style);
        if let (Some(block), Some(mesh)) = (&definition.block, look.mesh)
            && (item.is_placed || is_preview)
        {
            let [width, height] = [block.half_width, block.height].map(f64::from);
            let [x, y, z] = item.pos.map(f64::from);
            let [cos, sin] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]]
                [usize::from(item.turn)]
            .map(|v| v * width);
            #[rustfmt::skip]
            let tm = [
                cos, sin, 0.0, 0.0,
                -sin, cos, 0.0, 0.0,
                0.0, 0.0, height, 0.0,
                x, y, z, 1.0,
            ];
            placed.0.push((format!("{mesh}.akm"), tm));
            continue;
        }
        let Some(atlas) = sprites.loaded.get(look.sprite) else {
            continue;
        };
        // The blocks of a pile lie on one spot. All look the same way there: of different views at
        // the same depth, cells of each would show.
        let is_block = definition.block.is_some();
        let seed = if is_block { item.definition } else { item.id };
        queue.push(SpriteRenderEntry {
            sprite_name: look.sprite.to_string(),
            is_block,
            pos: item.pos,
            yaw: (u32::from(seed) * 37 % 360) as f32,
            frame: (step + usize::from(item.id & 7)) % atlas.anims[0],
            ..default()
        });
    }
}
