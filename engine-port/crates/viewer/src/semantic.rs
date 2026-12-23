//! Guesses what a rectangle of cells shows, from its place in the frame and its colours.
//! Ported from `semantic_dict.py`; the guess is a help for reading, not a contract.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::sheet::{Cell, MAGENTA, Rgb};

const ANGLES: [(&str, &str); 8] = [
    ("N", "north"),
    ("NE", "northeast"),
    ("E", "east"),
    ("SE", "southeast"),
    ("S", "south"),
    ("SW", "southwest"),
    ("W", "west"),
    ("NW", "northwest"),
];

/// Key colours that count as empty when the key of layer 0 is not known.
const KEYS: [Rgb; 2] = [MAGENTA, [1, 1, 1]];

const SKIN: [Rgb; 6] = [
    [255, 204, 153],
    [255, 178, 102],
    [204, 153, 102],
    [255, 220, 177],
    [230, 180, 140],
    [180, 120, 80],
];

/// Name, body group, first and last row, first and last column as parts of the frame.
type Part = (&'static str, &'static str, [f64; 2], [f64; 2]);

/// Small regions come before the ones that contain them.
const PARTS: [Part; 17] = [
    ("face_center", "face", [0.00, 0.52], [0.24, 0.76]),
    ("head_top", "head", [0.00, 0.14], [0.28, 0.72]),
    ("hair", "hair", [0.00, 0.24], [0.18, 0.82]),
    ("eyes_nose", "face", [0.18, 0.39], [0.28, 0.72]),
    ("mouth", "face", [0.39, 0.52], [0.34, 0.66]),
    ("left_arm", "arm", [0.30, 0.68], [0.00, 0.28]),
    ("right_arm", "arm", [0.30, 0.68], [0.72, 1.00]),
    ("weapon_hand", "weapon_hand", [0.38, 0.68], [0.76, 1.00]),
    ("left_foot", "foot", [0.90, 1.00], [0.08, 0.38]),
    ("right_foot", "foot", [0.90, 1.00], [0.62, 0.92]),
    ("left_leg", "leg", [0.62, 0.88], [0.16, 0.42]),
    ("right_leg", "leg", [0.62, 0.88], [0.58, 0.84]),
    ("pelvis", "pelvis", [0.52, 0.78], [0.24, 0.76]),
    ("seat_anchor", "seat", [0.56, 0.78], [0.30, 0.70]),
    ("head", "head", [0.00, 0.52], [0.14, 0.86]),
    ("torso", "torso", [0.30, 0.72], [0.18, 0.82]),
    ("legs", "leg", [0.62, 1.00], [0.10, 0.90]),
];

/// A region in cells of the frame, bounds included.
#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub name: &'static str,
    pub group: &'static str,
    pub rows: (usize, usize),
    pub cols: (usize, usize),
}

impl Region {
    fn contains(&self, y: usize, x: usize) -> bool {
        (self.rows.0..=self.rows.1).contains(&y) && (self.cols.0..=self.cols.1).contains(&x)
    }
}

/// The regions in a frame of this size.
pub fn regions(width: usize, height: usize) -> Vec<Region> {
    let scale = |[low, high]: [f64; 2], size: usize| {
        let last = size.saturating_sub(1);
        let low = ((low * size as f64) as usize).min(last);
        (
            low,
            ((high * size as f64 - 1e-9) as usize).min(last).max(low),
        )
    };
    PARTS
        .iter()
        .map(|&(name, group, rows, cols)| Region {
            name,
            group,
            rows: scale(rows, height),
            cols: scale(cols, width),
        })
        .collect()
}

/// The first region that contains the cell.
pub fn region_at(regions: &[Region], y: usize, x: usize) -> &'static str {
    regions
        .iter()
        .find(|region| region.contains(y, x))
        .map_or("unknown", |region| region.name)
}

/// How the engine sees a cell, given the key colour of layer 0 at its place.
#[derive(Debug, Clone, Copy)]
pub struct Transparency {
    pub bg_is_key: bool,
    pub fg_is_key: bool,
    pub bg: bool,
    pub fg: bool,
    pub visible: bool,
}

pub fn transparency(cell: Cell, key: Option<Rgb>) -> Transparency {
    let is_key = |color: Rgb| key == Some(color);
    let looks_like_key = |color: Rgb| key.is_none() && KEYS.contains(&color);
    let empty = cell.bg == MAGENTA;
    let bg = empty || is_key(cell.bg) || looks_like_key(cell.bg);
    let fg = empty || is_key(cell.fg) || looks_like_key(cell.fg);
    Transparency {
        bg_is_key: is_key(cell.bg),
        fg_is_key: is_key(cell.fg),
        bg,
        fg,
        visible: if matches!(cell.glyph, 0 | 32) {
            !bg
        } else {
            !(bg && fg)
        },
    }
}

#[derive(Debug, Serialize)]
pub struct Statistics {
    pub total: usize,
    pub transparent_count: usize,
    pub transparent_ratio: f64,
    pub color_counts: Map<String, Value>,
    pub dominant_color: String,
    pub glyph_counts: Map<String, Value>,
    pub dominant_glyph: String,
    pub has_skin: bool,
    pub has_gold: bool,
    pub has_metal: bool,
    pub bg_transparent_count: usize,
    pub fg_transparent_count: usize,
    pub layer0_key_match_count: usize,
    pub visible_cell_count: usize,
}

/// The guess for a rectangle, in the order of the fields in the dump.
#[derive(Debug, Serialize)]
pub struct Guess {
    pub body_part: String,
    pub body_group: String,
    pub region_name: String,
    pub direction: &'static str,
    pub frame_role: &'static str,
    pub semantic_bits: Vec<String>,
    pub semantic_id: String,
    pub equipment: &'static str,
    pub anim_state: &'static str,
    pub sprite_type: &'static str,
    pub frame_idx: usize,
    pub angle: usize,
    pub frame_w: usize,
    pub frame_h: usize,
    pub confidence: f64,
    pub stats: Statistics,
}

/// Where the rectangle was taken from.
#[derive(Debug, Clone, Copy)]
pub struct Selection {
    pub sprite_type: &'static str,
    pub frame: usize,
    pub angle: usize,
    pub frame_size: (usize, usize),
    pub rows: (usize, usize),
    pub cols: (usize, usize),
}

/// Guesses for the cells of `selection`, each with the key colour of layer 0 if known.
/// Without the name of a region, the one with the most cells counts.
pub fn identify(
    cells: &[(Cell, Option<Rgb>)],
    selection: Selection,
    region: Option<&'static str>,
) -> Guess {
    let Selection {
        sprite_type,
        frame,
        angle,
        frame_size,
        rows,
        cols,
    } = selection;
    let regions = regions(frame_size.0, frame_size.1);
    let part = region.unwrap_or_else(|| most_frequent_region(&regions, rows, cols));
    let group = regions
        .iter()
        .find(|region| region.name == part)
        .map_or("unknown", |r| r.group);
    let focus = if part == "face_center" { "face" } else { part };
    let (direction, word) = ANGLES[angle % ANGLES.len()];
    let role = match (sprite_type, frame) {
        ("attack", _) => "attack",
        ("plydie", _) => "death",
        (_, 0) => "idle",
        ("bigbee", _) => "flight",
        _ => "walk",
    };
    let stats = analyze(cells);
    let equipment = equipment(part, &stats);
    let mut confidence = 1.0;
    if stats.transparent_ratio > 0.7 {
        confidence *= 0.4;
    }
    if part == "unknown" {
        confidence *= 0.5;
    }
    if equipment.ends_with("_unknown") {
        confidence *= 0.7;
    }
    Guess {
        body_part: part.to_owned(),
        body_group: group.to_owned(),
        region_name: part.to_owned(),
        direction,
        frame_role: role,
        semantic_bits: [sprite_type, "sprite", focus, word, role]
            .map(str::to_owned)
            .to_vec(),
        semantic_id: format!("{sprite_type}_sprite_{focus}_{word}"),
        equipment,
        anim_state: animation(part, &stats, sprite_type, frame),
        sprite_type,
        frame_idx: frame,
        angle,
        frame_w: frame_size.0,
        frame_h: frame_size.1,
        confidence: f64::round(confidence * 1000.0) / 1000.0,
        stats,
    }
}

fn most_frequent_region(
    regions: &[Region],
    rows: (usize, usize),
    cols: (usize, usize),
) -> &'static str {
    let mut votes = vec![0; regions.len() + 1];
    for y in rows.0..=rows.1 {
        for x in cols.0..=cols.1 {
            let found = regions.iter().position(|region| region.contains(y, x));
            votes[found.unwrap_or(regions.len())] += 1;
        }
    }
    // Of two equal numbers the region that comes first wins.
    let most = votes.iter().max().copied().unwrap_or(0);
    let first = votes
        .iter()
        .position(|&count| count == most)
        .unwrap_or(regions.len());
    regions.get(first).map_or("unknown", |region| region.name)
}

fn add(counts: &mut Map<String, Value>, name: &str, amount: usize) {
    let before = count(counts, name);
    counts.insert(name.to_owned(), Value::from(before + amount));
}

fn count(counts: &Map<String, Value>, name: &str) -> usize {
    counts.get(name).and_then(Value::as_u64).unwrap_or(0) as usize
}

/// The first of the largest counts.
fn dominant(counts: &Map<String, Value>, empty: &str) -> String {
    let most = counts.values().filter_map(Value::as_u64).max();
    let first = counts.iter().find(|(_, count)| count.as_u64() == most);
    first.map_or(empty, |(name, _)| name).to_owned()
}

fn analyze(cells: &[(Cell, Option<Rgb>)]) -> Statistics {
    let mut colors = Map::new();
    let mut glyphs = Map::new();
    let (mut bg_count, mut fg_count, mut key_count, mut visible_count) = (0, 0, 0, 0);
    for &(cell, key) in cells {
        let flags = transparency(cell, key);
        let glyph = glyph_category(cell.glyph);
        if flags.bg {
            bg_count += 1;
        } else {
            add(&mut colors, color_category(cell.bg), 2);
        }
        if flags.fg {
            fg_count += 1;
        } else if !matches!(cell.glyph, 0 | 32) {
            add(&mut colors, color_category(cell.fg), 1);
        }
        key_count += usize::from(flags.bg_is_key || flags.fg_is_key);
        visible_count += usize::from(flags.visible);
        if flags.visible || glyph == "empty" {
            add(&mut glyphs, glyph, 1);
        }
    }
    colors.shift_remove("transparent");
    Statistics {
        total: cells.len(),
        transparent_count: bg_count,
        transparent_ratio: bg_count as f64 / cells.len().max(1) as f64,
        dominant_color: dominant(&colors, "transparent"),
        dominant_glyph: dominant(&glyphs, "empty"),
        has_skin: count(&colors, "skin") > 0,
        has_gold: count(&colors, "gold") > 0,
        has_metal: count(&colors, "metal") > 0,
        color_counts: colors,
        glyph_counts: glyphs,
        bg_transparent_count: bg_count,
        fg_transparent_count: fg_count,
        layer0_key_match_count: key_count,
        visible_cell_count: visible_count,
    }
}

fn color_category(color: Rgb) -> &'static str {
    let [r, g, b] = color.map(i32::from);
    let skin = || {
        (200..=255).contains(&r)
            && (140..=210).contains(&g)
            && (80..=170).contains(&b)
            && r > g
            && g > b
    };
    if KEYS.contains(&color) {
        "transparent"
    } else if SKIN.contains(&color) || skin() {
        "skin"
    } else if r > 180 && g > 150 && b < 80 {
        "gold"
    } else if (r - g).abs() < 30 && (g - b).abs() < 30 && r > 100 {
        "metal"
    } else if r < 80 && g < 80 && b < 80 {
        "dark"
    } else if b > 140 && b > r + 40 && b > g + 30 {
        "cloth_blue"
    } else {
        "colored"
    }
}

fn glyph_category(glyph: u32) -> &'static str {
    match glyph {
        0 | 32 => "empty",
        219..=223 => "block",
        176..=178 => "dither",
        179..=218 => "line",
        9 | 10 | 254 | 233 | 248 | 249 => "round",
        65..=90 => "upper",
        97..=122 => "lower",
        48..=57 => "digit",
        _ => "symbol",
    }
}

fn equipment(part: &str, stats: &Statistics) -> &'static str {
    let color = stats.dominant_color.as_str();
    if stats.transparent_ratio > 0.85 {
        return "empty_slot";
    }
    match part {
        "mouth" | "eyes_nose" | "face_center" | "head" => {
            if stats.has_skin {
                "bare_head"
            } else if stats.has_gold {
                "helmet_gold"
            } else if stats.has_metal {
                "helmet_metal"
            } else if color == "dark" {
                "helmet_dark"
            } else {
                "helmet_unknown"
            }
        }
        "hair" | "head_top" => {
            if stats.has_gold {
                "helmet_gold"
            } else if stats.has_metal {
                "helmet_metal"
            } else if color == "dark" {
                "hair_dark"
            } else {
                "hair_other"
            }
        }
        "torso" | "pelvis" | "seat_anchor" => {
            if stats.has_gold {
                "armor_gold"
            } else if stats.has_metal {
                "armor_metal"
            } else if color == "dark" {
                "armor_dark"
            } else if color == "cloth_blue" {
                "shirt_blue"
            } else if !stats.has_skin {
                "armor_unknown"
            } else if part == "torso" {
                "bare_torso"
            } else {
                "bare_pelvis"
            }
        }
        "left_arm" | "right_arm" | "weapon_hand" => {
            if stats.transparent_ratio > 0.5 {
                "no_weapon"
            } else {
                match stats.dominant_glyph.as_str() {
                    "line" => "weapon_sword",
                    "block" => "weapon_shield",
                    _ => "weapon_other",
                }
            }
        }
        "legs" | "left_leg" | "right_leg" | "left_foot" | "right_foot" => {
            if color == "dark" {
                "pants_dark"
            } else if stats.has_skin {
                "bare_legs"
            } else {
                "pants_other"
            }
        }
        _ => "unknown_equipment",
    }
}

fn animation(part: &str, stats: &Statistics, sprite_type: &str, frame: usize) -> &'static str {
    let is_leg = matches!(
        part,
        "legs" | "left_leg" | "right_leg" | "left_foot" | "right_foot"
    );
    match (sprite_type, frame) {
        ("plydie", _) => "dying",
        ("attack", _) => "attacking",
        (_, 0) => "idle",
        ("bigbee", _) => "flying",
        _ if is_leg && stats.transparent_ratio < 0.3 => "walking_mid_stride",
        _ => "walking",
    }
}
