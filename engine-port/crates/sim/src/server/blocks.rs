//! Where blocks can be placed. The client uses the same to show the place in advance.

use super::terrain_height;
use crate::catalog;
use crate::movement::{Block, HEIGHT_SCALE, Mount, Surroundings, radius};

/// A block goes on top of others up to this many times its height above the feet of the player.
const MAX_LAYERS: f32 = 4.0;
/// Space between the player and the block.
const GAP: f32 = 0.5;
/// Raw height that players and NPCs need.
const BODY_HEIGHT: f32 = 2.0 * HEIGHT_SCALE;

/// The box of a block that stands at `pos`.
pub fn placed(kind: &catalog::Block, item_id: u16, pos: [f32; 3]) -> Block {
    Block {
        item_id,
        pos,
        half_extent: kind.half_width,
        height: kind.height,
    }
}

/// Where a block comes to stand: ahead of the player, in line with the blocks nearby, and on top
/// of what is there. `blocks` are all placed ones in the order of the item list of the server.
pub fn target_position(
    map: &dyn Surroundings,
    blocks: &[Block],
    kind: &catalog::Block,
    player: [f32; 3],
    facing: f32,
    mount: Mount,
) -> [f32; 3] {
    let least = radius(mount) + kind.half_width + GAP;
    let distance = kind.place_distance.max(least);
    // C++ forgets that 0 degrees are south and places blocks beside the player.
    let (sin, cos) = (facing - 90.0).to_radians().sin_cos();
    let ahead = [player[0] + cos * distance, player[1] + sin * distance];
    let [x, y] = snap(ahead.map(|v| v.floor() + 0.5), kind.half_width, blocks);

    let highest = player[2] + kind.height * MAX_LAYERS;
    let mut z = terrain_height(map, x, y, player[2]);
    for block in blocks {
        let is_below = (block.pos[0] - x).abs() <= block.half_extent
            && (block.pos[1] - y).abs() <= block.half_extent;
        let top = block.pos[2] + block.height;
        if is_below && top > z && top <= highest {
            z = top;
        }
    }
    [x, y, z]
}

/// Aligns a place with the nearest block: on it, or right beside it.
fn snap([x, y]: [f32; 2], half: f32, blocks: &[Block]) -> [f32; 2] {
    let offset = |block: &Block| [x - block.pos[0], y - block.pos[1]];
    let is_over = |block: &Block| offset(block).iter().all(|d| d.abs() <= block.half_extent);
    let mut nearest: Option<&Block> = None;
    let mut best = (half * 2.0 + 1.0) * (half * 2.0 + 1.0);
    for block in blocks {
        let [dx, dy] = offset(block);
        let distance = dx * dx + dy * dy;
        if distance <= best {
            best = distance;
            nearest = Some(block);
            if is_over(block) {
                break;
            }
        }
    }
    let Some(block) = nearest else {
        return [x, y];
    };
    let [bx, by, _] = block.pos;
    let [dx, dy] = offset(block);
    let beside = block.half_extent + half;
    if is_over(block) {
        [bx, by]
    } else if dx.abs() >= dy.abs() {
        [bx + if dx >= 0.0 { beside } else { -beside }, by]
    } else {
        [bx, by + if dy >= 0.0 { beside } else { -beside }]
    }
}

/// Whether no block and nobody of `bodies` is in the way.
pub fn is_free(
    pos: [f32; 3],
    kind: &catalog::Block,
    blocks: &[Block],
    mut bodies: impl Iterator<Item = ([f32; 3], Mount)>,
) -> bool {
    let bottom = pos[2];
    let top = bottom + kind.height;
    let is_near = |other: [f32; 3], radius: f32| {
        let reach = kind.half_width + radius;
        super::distance_squared(other, pos) < reach * reach
    };
    let hits_block = |block: &Block| {
        is_near(block.pos, block.half_extent)
            && top > block.pos[2]
            && bottom < block.pos[2] + block.height
    };
    let hits_body = |(body, mount): ([f32; 3], Mount)| {
        is_near(body, radius(mount)) && top >= body[2] && bottom <= body[2] + BODY_HEIGHT
    };
    !blocks.iter().any(hits_block) && !bodies.any(hits_body)
}

