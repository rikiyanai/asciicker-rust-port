//! Shape and colours of the beam in screen cells.
//!
//! Row 0 is the first row under the hull, rows grow towards the ground, and `rows` is the distance
//! between them, so the ground row is `rows - 1`. The rows after it are nearer to the viewer and
//! hold only the lit ground and its shadow ring. `dx` is the column relative to the axis.

const HULL_HALF_WIDTH: f32 = 3.5;
const GROUND_HALF_WIDTH: f32 = 11.0;
const MOTES: u32 = 6;
const MOTE_TICKS_PER_ROW: u32 = 2;
const GLOW_HALF_WIDTH: f32 = GROUND_HALF_WIDTH + 2.5;
const GLOW_HALF_HEIGHT: f32 = 3.0;
pub const RING_HALF_WIDTH: f32 = GLOW_HALF_WIDTH + 2.5;
pub const RING_HALF_HEIGHT: f32 = GLOW_HALF_HEIGHT + 1.0;
/// Rows below the ground row that can hold lit ground.
const FOOT_ROWS: i32 = 4;
/// Rows under the hull darkened by its shadow.
const HULL_SHADOW_ROWS: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CellKind {
    /// The two bright bands of the cone.
    Core = 1,
    /// The two dark bands of the cone.
    Edge = 2,
    Mote = 3,
    /// Lit ground.
    Glow = 4,
    /// Shadow around the lit ground.
    Ring = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub kind: CellKind,
    /// CP437 glyph; 0 for lit ground and its ring, which keep the glyph they fall on.
    pub glyph: u8,
    /// 0 brightest to 3 darkest.
    pub band: u8,
    /// Strength of the hull's shadow, 0 to 2.
    pub shadow: u8,
}

fn hash(a: u32, b: u32, c: u32, d: u32) -> u32 {
    let mut h = 0x9E37_79B9 ^ a;
    h = (h ^ b.wrapping_add(0x7F4A_7C15)).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = (h ^ c.wrapping_add(0x1656_67B1)).wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = (h ^ d.wrapping_add(0x27D4_EB2F)).wrapping_mul(0x85EB_CA6B);
    h ^ (h >> 15)
}

/// Rows lit from the hull down for a beam of this length.
fn visible_rows(rows: i32, length: f32) -> i32 {
    if rows <= 0 || length.is_nan() || length <= 0.0 {
        0
    } else if length >= 1.0 {
        rows
    } else {
        ((length * rows as f32).ceil() as i32).min(rows)
    }
}

/// The last row that can hold a cell of the beam.
pub fn max_row(rows: i32) -> i32 {
    rows - 1 + FOOT_ROWS
}

/// Half the width of the cone, in cells.
pub fn half_width(row: i32, rows: i32) -> f32 {
    let t = (row as f32 / (rows - 1).max(1) as f32).clamp(0.0, 1.0);
    HULL_HALF_WIDTH + (GROUND_HALF_WIDTH - HULL_HALF_WIDTH) * t
}

/// How far from the axis cells of this row can lie.
pub fn row_reach(row: i32, rows: i32) -> i32 {
    let cone = if row < rows {
        (half_width(row, rows) + 0.25) as i32
    } else {
        0
    };
    let ey = (row - (rows - 1)) as f32 / RING_HALF_HEIGHT;
    if ey > -1.0 && ey < 1.0 {
        cone.max(RING_HALF_WIDTH as i32 + 1)
    } else {
        cone
    }
}

/// Column, row and glyph of a mote: it rises from the ground to the hull and starts again in
/// another column. All rise at one speed, evenly spaced.
fn mote(i: u32, rows: i32, tick: u32, seed: u32) -> Option<(i32, i32, u8)> {
    if rows < 3 {
        return None;
    }
    let travel = (rows - 1) as u32;
    let step = (tick / MOTE_TICKS_PER_ROW)
        .wrapping_add(i * travel / MOTES)
        .wrapping_add(hash(seed, 0xA11CE, 0, 0) % travel);
    let row = rows - 1 - (step % travel) as i32;
    let h = hash(i, seed, step / travel, 0xB0B0);
    let half = (half_width(row, rows) as i32 - 1).max(0);
    let dx = (h % (2 * half + 1) as u32) as i32 - half;
    Some((dx, row, [250, 249, 15][((h >> 12) % 3) as usize]))
}

/// The cell of the beam at a place, or `None` where there is none.
pub fn cell_at(dx: i32, row: i32, rows: i32, length: f32, tick: u32, seed: u32) -> Option<Cell> {
    if rows < 2 || row < 0 || row > max_row(rows) {
        return None;
    }
    let visible = visible_rows(rows, length);
    if visible <= 0 {
        return None;
    }

    let half = half_width(row, rows);
    let distance = dx.abs() as f32;
    if row < visible && distance <= half + 0.25 {
        let shadow = (HULL_SHADOW_ROWS - row).max(0) as u8;
        let mote = (0..MOTES)
            .filter_map(|i| mote(i, rows, tick, seed))
            .find(|&(mote_dx, mote_row, _)| mote_dx == dx && mote_row == row);
        if let Some((_, _, glyph)) = mote {
            return Some(Cell {
                kind: CellKind::Mote,
                glyph,
                band: 0,
                shadow,
            });
        }
        let n = distance / (half + 0.5);
        let mut band = match n {
            _ if n < 0.24 => 0,
            _ if n < 0.50 => 1,
            _ if n < 0.76 => 2,
            _ => 3,
        };
        let is_tip = length < 1.0 && row == visible - 1;
        if is_tip {
            band = band.max(2);
        }
        if band >= 2 {
            // The dark bands shimmer.
            match hash(dx as u32, row as u32, tick / 2, seed) & 7 {
                0 if band == 3 => return None,
                0 => band = 3,
                1 => band = 5 - band,
                _ => {}
            }
        }
        return Some(Cell {
            kind: if band < 2 {
                CellKind::Core
            } else {
                CellKind::Edge
            },
            glyph: [219, 178, 177, 176][usize::from(band)],
            band,
            shadow,
        });
    }

    if visible < rows {
        return None;
    }
    let dy = (row - (rows - 1)) as f32;
    // Below 1 so that the ellipses do not end in a single cell.
    let distance = |half_width: f32, half_height: f32| {
        let (ex, ey) = (dx as f32 / half_width, dy / half_height);
        ex * ex + ey * ey
    };
    let ground = |kind, band| {
        Some(Cell {
            kind,
            glyph: 0,
            band,
            shadow: 0,
        })
    };
    match distance(GLOW_HALF_WIDTH, GLOW_HALF_HEIGHT) {
        d if d < 0.30 => ground(CellKind::Glow, 1),
        d if d < 0.65 => ground(CellKind::Glow, 2),
        d if d < 0.97 => ground(CellKind::Glow, 3),
        _ if distance(RING_HALF_WIDTH, RING_HALF_HEIGHT) < 0.97 => ground(CellKind::Ring, 0),
        _ => None,
    }
}

/// Levels of the 6x6x6 colour cube.
type Rgb = [i32; 3];

/// Blends a cube colour towards `target` by `amount` sixteenths. Colours outside the cube count
/// as dark grey.
fn mix(color: u8, target: Rgb, amount: i32) -> u8 {
    let from = match color {
        16..=231 => {
            let v = i32::from(color) - 16;
            [v / 36, v / 6 % 6, v % 6]
        }
        _ => [1; 3],
    };
    let [r, g, b] =
        std::array::from_fn(|i| (from[i] * 16 + (target[i] - from[i]) * amount + 8) >> 4);
    (16 + 36 * r + 6 * g + b) as u8
}

const BAND_FG: [Rgb; 4] = [[5, 5, 2], [5, 5, 1], [5, 4, 0], [4, 2, 0]];
const BAND_BG: [Rgb; 4] = [[5, 5, 1], [5, 4, 0], [4, 3, 0], [3, 2, 0]];
const BAND_FG_AMOUNT: [i32; 4] = [15, 15, 14, 13];
const BAND_BG_AMOUNT: [i32; 4] = [13, 12, 12, 11];
const DETAIL_FG: Rgb = [5, 4, 1];
const DETAIL_BG: Rgb = [5, 3, 0];
const HULL_SHADOW: Rgb = [2, 1, 0];

/// Lights a screen cell given as glyph, foreground, background. `average` is the mean colour of
/// the cell; `is_sprite` cells keep their glyph and are only tinted.
pub fn shade(target: [u8; 3], average: u8, cell: Cell, is_sprite: bool) -> [u8; 3] {
    let [mut glyph, mut fg, mut bg] = target;
    let band = usize::from(cell.band);
    match cell.kind {
        CellKind::Core | CellKind::Edge => {
            let (fg_amount, bg_amount) = (BAND_FG_AMOUNT[band], BAND_BG_AMOUNT[band]);
            if is_sprite {
                fg = mix(fg, DETAIL_FG, fg_amount / 2);
                bg = mix(bg, DETAIL_BG, bg_amount / 2);
            } else {
                glyph = cell.glyph;
                fg = mix(average, BAND_FG[band], fg_amount);
                bg = mix(average, BAND_BG[band], bg_amount);
            }
            if cell.shadow > 0 {
                fg = mix(fg, HULL_SHADOW, 4 * i32::from(cell.shadow));
                bg = mix(bg, HULL_SHADOW, 5 * i32::from(cell.shadow));
            }
        }
        CellKind::Mote => {
            glyph = cell.glyph;
            fg = if glyph == 15 { 231 } else { 229 };
            bg = mix(average, BAND_BG[1], BAND_BG_AMOUNT[0]);
        }
        CellKind::Glow => {
            let strength = 3 - i32::from(cell.band.clamp(1, 3));
            let (fg_target, bg_target) = if strength == 2 {
                ([5, 5, 1], [5, 4, 0])
            } else {
                ([5, 4, 1], [5, 3, 0])
            };
            fg = mix(fg, fg_target, 10 + 2 * strength);
            bg = mix(bg, bg_target, 8 + 2 * strength);
        }
        CellKind::Ring => {
            fg = mix(fg, [0; 3], 7);
            bg = mix(bg, [0; 3], 7);
        }
    }
    [glyph, fg, bg]
}
