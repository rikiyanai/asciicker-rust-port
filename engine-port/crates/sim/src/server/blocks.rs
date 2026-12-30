//! Where blocks can be placed. The client uses the same to show the place in advance.

use super::terrain_height;
use crate::catalog;
use crate::movement::{Block, HEIGHT_SCALE, Mount, Surroundings, radius};
use crate::protocol::{ItemChange, item_state};

/// Space between the player and the block.
const GAP: f32 = 0.5;
/// How far from its side a standing block can be taken back: a little more than the place where a
/// rider has put it.
const REACH: f32 = 4.0;
/// Raw height that players and NPCs need.
const BODY_HEIGHT: f32 = 2.0 * HEIGHT_SCALE;

/// The block that stands at `pos`.
pub fn placed(kind: &catalog::Block, item_id: u16, pos: [f32; 3], turn: u8) -> Block {
    Block {
        item_id,
        pos,
        half_extent: kind.half_width,
        height: kind.height,
        parts: kind.parts,
        turn,
    }
}

/// The block that a client was told of, if it is one that stands.
pub fn told(change: &ItemChange) -> Option<Block> {
    const PLACED: u16 = item_state::PLACED | item_state::COLLIDABLE;
    let kind = catalog::item(change.definition)?.block.as_ref()?;
    let turn = (change.state_flags & item_state::TURN) / turn_flags(1);
    (change.state_flags & PLACED == PLACED)
        .then(|| placed(kind, change.item_id, change.pos, turn as u8))
}

/// Whether a player can take this standing block back. C++ measures to its center, as for things
/// that lie around, which is out of reach for who stands at a corner of the block or has just
/// placed it.
pub fn is_in_reach(block: &Block, player: [f32; 3]) -> bool {
    block.boxes().any(|[low, high]| {
        let gap = [0, 1].map(|i| (low[i] - player[i]).max(player[i] - high[i]).max(0.0));
        gap[0].hypot(gap[1]) <= REACH
    })
}

pub(super) fn turn_flags(turn: u8) -> u16 {
    u16::from(turn) << item_state::TURN.trailing_zeros()
}

/// Which way a block is turned that a player with this `facing` places.
pub fn turn(kind: &catalog::Block, facing: f32) -> u8 {
    if kind.is_directed {
        (facing / 90.0).round().rem_euclid(4.0) as u8
    } else {
        0
    }
}

/// What is around somebody who places a block.
pub struct Site<'a> {
    pub map: &'a dyn Surroundings,
    /// All placed ones in the order of the item list of the server.
    pub blocks: &'a [Block],
    /// Everybody who can be in the way.
    pub bodies: &'a [([f32; 3], Mount)],
}

/// How much farther than usual and how many degrees to the side a block can go if somebody is in the
/// way, such as a companion. C++ then places none.
const ASIDE: [(f32, f32); 11] = [
    (0.0, 0.0),
    (1.0, 0.0),
    (2.0, 0.0),
    (3.0, 0.0),
    (4.5, 0.0),
    (0.0, 45.0),
    (0.0, -45.0),
    (2.0, 45.0),
    (2.0, -45.0),
    (0.0, 90.0),
    (0.0, -90.0),
];

/// The block as it would stand if this player placed it, `lift` higher than it fits. `None` if there
/// is no room. On a stack that is as high as the player reaches there is none: the block does not
/// go beside it.
pub fn find_place(
    site: &Site,
    kind: &catalog::Block,
    item_id: u16,
    (player, mount): ([f32; 3], Mount),
    facing: f32,
    lift: f32,
) -> Option<Block> {
    let tries = if site.map.has_faults_of_cpp() {
        1
    } else {
        ASIDE.len()
    };
    let mut places = ASIDE[..tries].iter().map(|&(farther, aside)| {
        let way = (farther, facing + aside);
        let mut pos = target_position(site.map, site.blocks, kind, player, way, mount);
        pos[2] += lift;
        placed(kind, item_id, pos, turn(kind, facing))
    });
    let first = places.next()?;
    if hits_block(&first, site.blocks) {
        return None;
    }
    let is_free = |block: &Block| !hits_block(block, site.blocks) && !hits_body(block, site.bodies);
    std::iter::once(first).chain(places).find(is_free)
}

/// Where a block comes to stand: ahead of the player, in line with the blocks nearby, and on top
/// of what is there. `blocks` are all placed ones in the order of the item list of the server.
fn target_position(
    map: &dyn Surroundings,
    blocks: &[Block],
    kind: &catalog::Block,
    player: [f32; 3],
    (farther, facing): (f32, f32),
    mount: Mount,
) -> [f32; 3] {
    let least = radius(mount) + kind.half_width + GAP;
    let distance = kind.place_distance.max(least) + farther;
    // C++ forgets that 0 degrees are south and places blocks beside the player.
    let (sin, cos) = (facing - 90.0).to_radians().sin_cos();
    let ahead = [player[0] + cos * distance, player[1] + sin * distance];
    let ahead = ahead.map(|v| v.floor() + 0.5);
    let [x, y] = if kind.is_deck {
        snap_deck(ahead, kind, blocks)
    } else {
        snap(ahead, kind.half_width, blocks).unwrap_or(ahead)
    };

    let highest = player[2] + kind.reach;
    let mut z = terrain_height(map, x, y, player[2]);
    for block in blocks {
        let is_below = kind.is_deck
            || (block.pos[0] - x).abs() <= block.half_extent
                && (block.pos[1] - y).abs() <= block.half_extent;
        if !is_below {
            continue;
        }
        for [low, high] in block.boxes() {
            let is_below = (0..2).all(|i| is_over(i, low, high, [x, y], kind.half_width));
            if is_below && high[2] > z && high[2] <= highest {
                z = high[2];
            }
        }
    }
    [x, y, z]
}

/// Aligns a deck with others like it, so that they make a floor, or else with the nearest block that
/// is under it.
fn snap_deck(at: [f32; 2], kind: &catalog::Block, blocks: &[Block]) -> [f32; 2] {
    let is_deck = |block: &&Block| block.parts == kind.parts && block.height == kind.height;
    let decks: Vec<Block> = blocks.iter().filter(is_deck).copied().collect();
    if let Some(beside_others) = snap(at, kind.half_width, &decks) {
        return beside_others;
    }
    let offset = |block: &Block| [at[0] - block.pos[0], at[1] - block.pos[1]];
    let is_under = |block: &&Block| {
        let reach = kind.half_width + block.half_extent;
        offset(block).iter().all(|d| d.abs() < reach)
    };
    let distance = |block: &&Block| offset(block).iter().map(|d| d * d).sum::<f32>();
    let under = blocks.iter().filter(is_under);
    let nearest = under.min_by(|a, b| distance(a).total_cmp(&distance(b)));
    nearest.map_or(at, |block| [block.pos[0], block.pos[1]])
}

/// Aligns a place with the nearest block: on it, or right beside it. `None` if none is near.
fn snap([x, y]: [f32; 2], half: f32, blocks: &[Block]) -> Option<[f32; 2]> {
    let offset = |block: &Block| [x - block.pos[0], y - block.pos[1]];
    let is_over = |block: &Block| offset(block).iter().all(|d| d.abs() <= block.half_extent);
    let mut nearest: Option<&Block> = None;
    let mut best = f32::INFINITY;
    for block in blocks {
        let [dx, dy] = offset(block);
        let distance = dx * dx + dy * dy;
        let reach = half + block.half_extent + 1.0;
        if distance <= best && distance <= reach * reach {
            best = distance;
            nearest = Some(block);
            if is_over(block) {
                break;
            }
        }
    }
    let block = nearest?;
    let [bx, by, _] = block.pos;
    let [dx, dy] = offset(block);
    let beside = block.half_extent + half;
    Some(if is_over(block) {
        [bx, by]
    } else if dx.abs() >= dy.abs() {
        [bx + if dx >= 0.0 { beside } else { -beside }, by]
    } else {
        [bx, by + if dy >= 0.0 { beside } else { -beside }]
    })
}

/// Whether the square around `center` overlaps a box along an axis.
fn is_over(axis: usize, low: [f32; 3], high: [f32; 3], center: [f32; 2], half: f32) -> bool {
    center[axis] + half > low[axis] && center[axis] - half < high[axis]
}

/// Whether another block is in the way of a new `block`.
fn hits_block(block: &Block, blocks: &[Block]) -> bool {
    blocks.iter().any(|other| {
        // As in C++ blocks can get into the corners of others.
        is_near(block, other.pos, other.half_extent)
            && block.boxes().any(|[low, high]| {
                let overlaps =
                    |[l, h]: [[f32; 3]; 2]| (0..3).all(|i| low[i] < h[i] && l[i] < high[i]);
                other.boxes().any(overlaps)
            })
    })
}

/// Whether somebody of `bodies` is in the way of a new `block`.
fn hits_body(block: &Block, bodies: &[([f32; 3], Mount)]) -> bool {
    let bottom = block.pos[2];
    let top = bottom + block.height;
    bodies.iter().any(|&(body, mount)| {
        is_near(block, body, radius(mount)) && top >= body[2] && bottom <= body[2] + BODY_HEIGHT
    })
}

fn is_near(block: &Block, other: [f32; 3], radius: f32) -> bool {
    let reach = block.half_extent + radius;
    super::distance_squared(other, block.pos) < reach * reach
}
