//! The diagonals that split height cells, as they are once a map is loaded.
//!
//! C++ adds the patches of a map one after the other. Each one updates the diagonals of the
//! cells around it (`Tap3x3::Update` in `terrain.cpp`), but keeps those it has in the file.
//! So a cell at the edge of a patch depends on the patches that come after it.

use std::collections::HashMap;

use crate::a3d::{HEIGHT_CELLS, TerrainPatch};

const CELLS: i32 = HEIGHT_CELLS as i32;

/// A patch and its neighbors, `[y][x]`, as indices. `None` for those not loaded yet.
type Neighbors = [[Option<usize>; 3]; 3];

/// Change the diagonals of `patches`, in the order of the file, to those of the loaded map.
pub fn settle_diagonals(patches: &mut [TerrainPatch]) {
    let mut loaded: HashMap<(i32, i32), usize> = HashMap::with_capacity(patches.len());
    for i in 0..patches.len() {
        let (x, y) = (patches[i].x, patches[i].y);
        loaded.insert((x, y), i);
        let neighbors: Neighbors = std::array::from_fn(|dy| {
            std::array::from_fn(|dx| {
                let at = (x + dx as i32 - 1, y + dy as i32 - 1);
                loaded.get(&at).copied()
            })
        });
        for y in -1..=CELLS {
            for x in -1..=CELLS {
                let (px, u) = locate(x, |x| x >= CELLS);
                let (py, v) = locate(y, |y| y >= CELLS);
                if (px, py) == (1, 1) {
                    continue; // as in the file
                }
                if let Some(neighbor) = neighbors[py][px] {
                    let bit = 1 << (u + v * HEIGHT_CELLS);
                    if is_split_from_low_to_high(patches, &neighbors, x, y) {
                        patches[neighbor].diag |= bit;
                    } else {
                        patches[neighbor].diag &= !bit;
                    }
                }
            }
        }
    }
}

/// Which of the three patches along an axis has `cell`, and where in it.
fn locate(cell: i32, is_after: impl Fn(i32) -> bool) -> (usize, usize) {
    if cell < 0 {
        (0, (cell + CELLS) as usize)
    } else if is_after(cell) {
        (2, (cell - CELLS) as usize)
    } else {
        (1, cell as usize)
    }
}

fn is_split_from_low_to_high(
    patches: &[TerrainPatch],
    neighbors: &Neighbors,
    x: i32,
    y: i32,
) -> bool {
    let at = |dx: i32, dy: i32| -> i32 {
        let (px, u) = locate(x + dx, |x| x > CELLS);
        let (py, v) = locate(y + dy, |y| y > CELLS);
        let height = match neighbors[py][px] {
            Some(patch) => patches[patch].height[v][u],
            // The nearest one of the patch in the middle.
            None => {
                let nearest = |side, cell| [0, cell, HEIGHT_CELLS][side];
                let middle = neighbors[1][1].expect("just loaded");
                patches[middle].height[nearest(py, v)][nearest(px, u)]
            }
        };
        height.into()
    };
    let c0 = at(2, 2) + at(1, 2) + at(2, 1) + at(-1, -1) + at(-1, 0) + at(0, -1)
        - at(0, 0)
        - at(1, 1)
        - at(1, 0) * 2
        - at(0, 1) * 2;
    let c1 = at(-1, 2) + at(-1, 1) + at(0, 2) + at(2, -1) + at(1, -1) + at(2, 0)
        - at(0, 1)
        - at(1, 0)
        - at(0, 0) * 2
        - at(1, 1) * 2;
    c0.abs() > c1.abs()
}
