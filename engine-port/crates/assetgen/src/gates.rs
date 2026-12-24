//! Checks of a finished sheet against gross failures: empty, monotonous, unlike the picture.
//! They do not say that it looks good.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use asciicker_viewer::sheet::{Cell, MAGENTA};
use serde_json::{Value, json};

use crate::glyphs;
use crate::normalize::round4;
use crate::picture::Picture;
use crate::xp::Cells;

const MIN_OCCUPANCY: f64 = 0.05;
const MAX_SAME_GLYPH: f64 = 0.9;
const MAX_SAME_COLOR: f64 = 0.95;
const MIN_COHERENCE: f64 = 0.2;

#[derive(Debug)]
pub struct Gate {
    pub name: &'static str,
    pub passed: bool,
    /// Whether a failure stops the run; otherwise it is only a warning.
    pub hard: bool,
    pub score: f64,
    pub threshold: f64,
    pub details: Value,
}

impl Gate {
    pub fn to_json(&self) -> Value {
        json!({
            "gate": self.name,
            "verdict": if self.passed { "THRESHOLD_MET" } else { "THRESHOLD_BREACHED" },
            "score": self.score,
            "threshold": self.threshold,
            "details": self.details,
        })
    }
}

/// Checks the drawn cells against the picture they were made from.
pub fn check(cells: &Cells, source: &Picture) -> Vec<Gate> {
    vec![
        occupancy(&cells.cells),
        degenerate(cells),
        coherence(cells, source),
    ]
}

/// The mean of the scores, recorded as the quality of the sheet.
pub fn score(gates: &[Gate]) -> f64 {
    gates.iter().map(|gate| gate.score).sum::<f64>() / gates.len() as f64
}

fn is_blank(cell: &Cell) -> bool {
    matches!(cell.glyph, 0 | 32)
}

fn occupancy(cells: &[Cell]) -> Gate {
    let total = cells.len();
    let blank = cells.iter().filter(|cell| is_blank(cell)).count();
    let transparent = (cells.iter())
        .filter(|cell| is_blank(cell) && cell.bg == MAGENTA)
        .count();
    let part = |count: usize| count as f64 / total as f64;
    let occupied = part(total - blank);
    let glyphs = cells.iter().map(|cell| cell.glyph).collect::<HashSet<_>>();
    Gate {
        name: "G7_output_occupancy",
        passed: occupied >= MIN_OCCUPANCY,
        hard: true,
        score: round4((occupied / MIN_OCCUPANCY).min(1.0)),
        threshold: MIN_OCCUPANCY,
        details: json!({
            "total_cells": total,
            "occupied_cells": total - blank,
            "transparent_cells": transparent,
            "space_cells": blank - transparent,
            "occupancy": round4(occupied),
            "space_ratio": round4(part(blank - transparent)),
            "transparent_ratio": round4(part(transparent)),
            "unique_glyphs": glyphs.len(),
            "glyph_diversity": round4(glyphs.len() as f64 / 256.0),
        }),
    }
}

/// The most frequent value, its count, and how many different ones there are.
fn most_common<T: Copy + Eq + Hash + Ord>(
    values: impl Iterator<Item = T>,
) -> Option<(T, usize, usize)> {
    let mut counts = HashMap::new();
    for value in values {
        *counts.entry(value).or_insert(0) += 1;
    }
    let different = counts.len();
    let (value, count) = counts
        .into_iter()
        .max_by_key(|&(value, count)| (count, value))?;
    Some((value, count, different))
}

fn degenerate(cells: &Cells) -> Gate {
    let name = "G9_output_degenerate";
    let active = || {
        cells
            .cells
            .iter()
            .filter(|cell| cell.bg != MAGENTA || !is_blank(cell))
    };
    let total = active().count();
    let glyphs = most_common(active().map(|cell| cell.glyph));
    let colors = most_common(active().map(|cell| cell.fg));
    let (Some((glyph, glyph_count, glyphs)), Some((color, color_count, colors))) = (glyphs, colors)
    else {
        return Gate {
            name,
            passed: false,
            hard: true,
            score: 0.0,
            threshold: 0.0,
            details: json!({ "error": "no active cells in output" }),
        };
    };
    let glyph_ratio = glyph_count as f64 / total as f64;
    let color_ratio = color_count as f64 / total as f64;
    let worst = (glyph_ratio / MAX_SAME_GLYPH).max(color_ratio / MAX_SAME_COLOR);
    Gate {
        name,
        passed: glyph_ratio <= MAX_SAME_GLYPH && color_ratio <= MAX_SAME_COLOR,
        hard: true,
        score: round4((2.0 - worst).clamp(0.0, 1.0)),
        threshold: 0.0,
        details: json!({
            "total_active_cells": total,
            "top_glyph": glyph,
            "top_glyph_count": glyph_count,
            "glyph_ratio": round4(glyph_ratio),
            "glyph_threshold": MAX_SAME_GLYPH,
            "top_fg_color": color,
            "top_fg_count": color_count,
            "fg_ratio": round4(color_ratio),
            "fg_threshold": MAX_SAME_COLOR,
            "unique_glyphs": glyphs,
            "unique_fg_colors": colors,
        }),
    }
}

/// How well the brightness of the drawn sheet follows the picture.
fn coherence(cells: &Cells, source: &Picture) -> Gate {
    let drawn = glyphs::draw(&cells.cells, cells.width, [0; 3]);
    let scaled = source.resize_lanczos(drawn.width, drawn.height);
    let correlation = correlation(&brightness(&scaled), &brightness(&drawn));
    Gate {
        name: "G8_output_coherence",
        passed: correlation >= MIN_COHERENCE,
        hard: false,
        score: round4(correlation.max(0.0)),
        threshold: MIN_COHERENCE,
        details: json!({
            "luminance_correlation": round4(correlation),
            "source_size": [source.width, source.height],
            "rendered_size": [drawn.width, drawn.height],
        }),
    }
}

fn brightness(picture: &Picture) -> Vec<f64> {
    (picture.rgb.iter())
        .map(|color| {
            let [r, g, b] = color.map(f64::from);
            0.299 * r + 0.587 * g + 0.114 * b
        })
        .collect()
}

fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let (mean_a, mean_b) = (mean(a), mean(b));
    let sum = |term: fn(f64, f64) -> f64| -> f64 {
        a.iter()
            .zip(b)
            .map(|(a, b)| term(a - mean_a, b - mean_b))
            .sum()
    };
    let spread = (sum(|a, _| a * a) * sum(|_, b| b * b)).sqrt();
    if spread > 0.0 {
        sum(|a, b| a * b) / spread
    } else {
        0.0
    }
}
