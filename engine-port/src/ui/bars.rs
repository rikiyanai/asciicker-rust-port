//! The health and mana bars, ported from C++ `hp_bar.h`.

use super::cells::{UiCells, color::*};

pub const HEIGHT: i32 = 4;

const LIGHT_SHADE: u8 = 176;
const MEDIUM_SHADE: u8 = 177;
const DARK_SHADE: u8 = 178;
const LINE: u8 = 196;
const LOWER_HALF: u8 = 220;
const LEFT_HALF: u8 = 221;
const RIGHT_HALF: u8 = 222;
const UPPER_HALF: u8 = 223;

/// Draw a bar with its lower left corner at a position. `share` is how full it is, from
/// 0 to 1. The mana bar is the blue mirror image of the health bar.
pub fn paint(cells: &mut UiCells, x: i32, y: i32, width: i32, share: f32, is_mana: bool) {
    let (light, dark, near_end, far_end) = if is_mana {
        (LT_BLUE, DK_BLUE, (LT_BLUE, 191), (LT_CYAN, 218))
    } else {
        (LT_RED, DK_RED, (YELLOW, 218), (LT_RED, 191))
    };
    let (near_edge, far_edge) = if is_mana {
        (LEFT_HALF, RIGHT_HALF)
    } else {
        (RIGHT_HALF, LEFT_HALF)
    };
    // Columns count from the outer end, where the bar starts.
    let column = |i: i32| if is_mana { x + width - 1 - i } else { x + i };
    let filled = 1 + (share * (width - 2) as f32 + 0.5) as i32;
    let paper = |i: i32| if i < filled { dark } else { DK_GREY };

    // Widths of the bulge with the number and of the three steps beside it.
    let extra = (width - 10).max(0);
    let bulge = 4 + extra / 4;
    let [gap, slope, rest] = [1, 2, 3].map(|i| 1 + (extra + i) / 4);
    let [gap_at, slope_at, rest_at] = [2 + bulge, 2 + bulge + gap, 2 + bulge + gap + slope];
    let end = rest_at + rest;

    let percent = (share * 100.0 + 0.5) as i32;
    let number = if percent < 100 {
        format!(" {percent}%\0")
    } else {
        format!("{percent}%")
    };
    let mut number: [u8; 4] = std::array::from_fn(|i| number.as_bytes()[i]);
    if is_mana {
        number.reverse();
    }

    cells.put_over(column(1), y, UPPER_HALF, BLACK, 0x3);
    for i in 2..gap_at {
        cells.put(column(i), y, LOWER_HALF, BLACK, paper(i));
    }
    for i in gap_at..slope_at {
        cells.put_over(column(i), y, UPPER_HALF, BLACK, 0x3);
    }

    let y = y + 1;
    cells.put_over(column(0), y, near_edge, BLACK, 0x5);
    let shade = if 1 < filled { b' ' } else { MEDIUM_SHADE };
    cells.put(column(1), y, shade, BLACK, paper(1));
    for i in 2..gap_at {
        let digit = number.get(i as usize - 2).copied().unwrap_or(b' ');
        if i == 2 && i >= filled && percent < 100 {
            cells.put(column(i), y, LIGHT_SHADE, BLACK, DK_GREY);
        } else {
            cells.put(column(i), y, digit, WHITE, paper(i));
        }
    }
    for i in gap_at..slope_at {
        cells.put(column(i), y, b' ', WHITE, paper(i));
    }
    for i in slope_at..rest_at {
        cells.put(column(i), y, LOWER_HALF, BLACK, paper(i));
    }
    for i in rest_at..end {
        cells.put_over(column(i), y, UPPER_HALF, BLACK, 0x3);
    }

    let y = y + 1;
    cells.put_over(column(0), y, near_edge, BLACK, 0x5);
    for i in 1..end {
        let (fg, gl) = if i >= filled {
            let shade = match (i, end - i) {
                (1, _) | (_, 1) => DARK_SHADE,
                (2, _) | (_, 2) => MEDIUM_SHADE,
                _ => LIGHT_SHADE,
            };
            (BLACK, shade)
        } else if i + 1 < filled {
            if i == 1 { near_end } else { (light, LINE) }
        } else if i == 1 {
            (light, b',')
        } else {
            far_end
        };
        cells.put(column(i), y, gl, fg, paper(i));
    }
    cells.put_over(column(end), y, far_edge, BLACK, 0xA);

    for i in 1..end {
        cells.put_over(column(i), y + 1, LOWER_HALF, BLACK, 0xC);
    }
}
