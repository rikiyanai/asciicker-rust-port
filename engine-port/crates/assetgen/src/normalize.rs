//! Stage N0: finds the sprites of a sheet and centres them in frames of one size.

use std::collections::BTreeMap;
use std::path::Path;

use asciicker_viewer::sheet::{MAGENTA, Rgb};
use serde_json::json;

use crate::picture::{Picture, distance};
use crate::{Result, at, fail};

/// A colour further than this from every background colour belongs to a sprite.
const TOLERANCE: u32 = 30;
/// Smaller parts are dirt.
const MIN_SIZE: usize = 8;
/// A larger part of the picture is not one sprite.
const MAX_COVERAGE: f64 = 0.9;
const MIN_CONFIDENCE: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sprite {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

/// The sprites of a sheet, row by row, in frames of equal size.
#[derive(Debug)]
pub struct Normalized {
    pub frame_width: usize,
    pub frame_height: usize,
    /// Number of sprites in each row.
    pub rows: Vec<usize>,
    pub frames: Vec<Picture>,
    pub confidence: f64,
}

/// Finds the sprites and records them in `folder`. Fails if the sheet has none, or if they do not
/// look like a sheet.
pub fn normalize(sheet: &Picture, name: &str, source: &str, folder: &Path) -> Result<Normalized> {
    let mut sprites = find_sprites(sheet, &border_colors(sheet));
    if sprites.is_empty() {
        sprites = find_sprites(sheet, &[sheet.at(0, 0)]);
    }
    if sprites.is_empty() {
        fail!(
            "No sprites extracted. Sheet may be empty or its sprites smaller than {MIN_SIZE} px."
        );
    }
    let rows = rows(sprites);
    let confidence = confidence(&rows, sheet);
    let passed = confidence >= MIN_CONFIDENCE;
    let artifacts = folder.join("artifacts");
    let sizes: Vec<_> = (rows.iter().flatten())
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    let counts: Vec<usize> = rows.iter().map(Vec::len).collect();
    let status = if passed {
        "OK"
    } else {
        "FAILED: below confidence threshold"
    };
    let diagnostics = json!({
        "name": name,
        "status": status,
        "confidence": round4(confidence),
        "source_dimensions": [sheet.width, sheet.height],
        "detected_rows": rows.len(),
        "row_col_counts": counts,
        "total_sprites": sizes.len(),
        "sprite_sizes": sizes,
    });
    write_json(&artifacts.join("normalize_diagnostics.json"), &diagnostics)?;
    if !passed {
        fail!(
            "Normalization confidence {confidence:.2} is below threshold {MIN_CONFIDENCE:.2}. \
             Review artifacts at: {}",
            artifacts.display()
        );
    }

    let (frame_width, frame_height) = frame_size(&rows);
    let frames = (rows.iter().flatten())
        .map(|sprite| {
            let mut frame = Picture::new(frame_width, frame_height, MAGENTA);
            let part = sheet.crop(sprite.x, sprite.y, sprite.width, sprite.height);
            let (x, y) = centered(sprite, frame_width, frame_height);
            frame.paste(&part, x, y);
            frame
        })
        .collect();
    let normalized = Normalized {
        frame_width,
        frame_height,
        rows: counts,
        frames,
        confidence,
    };
    normalized.record(sheet, &rows, name, source, folder)?;
    Ok(normalized)
}

impl Normalized {
    /// Writes the frames, the sheet of frames, the source, the preview and the manifest.
    fn record(
        &self,
        sheet: &Picture,
        rows: &[Vec<Sprite>],
        name: &str,
        source: &str,
        folder: &Path,
    ) -> Result<()> {
        let (width, height) = (self.frame_width, self.frame_height);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut canonical = clear(columns * width, rows.len() * height);
        let mut frame_map = Vec::new();
        for (row, sprites) in rows.iter().enumerate() {
            for (column, sprite) in sprites.iter().enumerate() {
                let part = sheet.crop(sprite.x, sprite.y, sprite.width, sprite.height);
                let (x, y) = centered(sprite, width, height);
                let mut frame = clear(width, height);
                frame.paste(&part, x, y);
                canonical.paste(&frame, column * width, row * height);
                let file = format!("frames/dir_{row}/anim_0/frame_{column:03}.png");
                frame.save(&folder.join(&file))?;
                frame_map.push(json!({
                    "row": row,
                    "col": column,
                    "direction": format!("dir_{row}"),
                    "animation": "anim_0",
                    "frame_idx": column,
                    "file": file,
                }));
            }
        }
        let canonical_path = folder.join("spritesheet_canonical.png");
        canonical.save(&canonical_path)?;
        sheet.save(&folder.join("source.png"))?;
        preview(sheet, rows).save(&folder.join("artifacts/normalize_preview.png"))?;
        let manifest = json!({
            "name": name,
            "schema_version": 1,
            "grid": {
                "rows": rows.len(),
                "cols": columns,
                "frame_width": width,
                "frame_height": height,
            },
            "angles": rows.len(),
            "anim_frames": self.rows,
            "source_projs": 1,
            "frame_map": frame_map,
            "normalization": {
                "method": "extractor_cluster",
                "confidence": self.confidence,
                "bg_model": "color_corner",
                "bg_color": null,
                "sprite_count": self.frames.len(),
                "cluster_params": {
                    "alpha_threshold": 25,
                    "color_tolerance": f64::from(TOLERANCE),
                    "min_sprite_size": MIN_SIZE,
                    "overlap_threshold": 0.5,
                },
            },
            "source_path": source,
            "canonical_sheet_path": canonical_path,
        });
        write_json(&folder.join("manifest.json"), &manifest)
    }
}

/// A transparent picture.
fn clear(width: usize, height: usize) -> Picture {
    Picture {
        alpha: Some(vec![0; width * height]),
        ..Picture::new(width, height, [0; 3])
    }
}

fn centered(sprite: &Sprite, width: usize, height: usize) -> (usize, usize) {
    ((width - sprite.width) / 2, (height - sprite.height) / 2)
}

/// The size of the largest sprite, rounded up to whole cells of the converter that will read it.
fn frame_size(rows: &[Vec<Sprite>]) -> (usize, usize) {
    let largest = |size: fn(&Sprite) -> usize| rows.iter().flatten().map(size).max().unwrap_or(0);
    let (width, height) = (
        largest(|sprite| sprite.width),
        largest(|sprite| sprite.height),
    );
    let cell = crate::pipeline::Converter::for_size(width.max(height)).cell();
    (width.next_multiple_of(cell), height.next_multiple_of(cell))
}

/// Up to four frequent colours of the corners and of points on the border.
fn border_colors(sheet: &Picture) -> Vec<Rgb> {
    let (right, bottom) = (sheet.width - 1, sheet.height - 1);
    let mut points = vec![(0, 0), (right, 0), (0, bottom), (right, bottom)];
    for x in (0..sheet.width).step_by((sheet.width / 8).max(1)) {
        points.extend([(x, 0), (x, bottom)]);
    }
    for y in (0..sheet.height).step_by((sheet.height / 8).max(1)) {
        points.extend([(0, y), (right, y)]);
    }
    let mut counts: Vec<(Rgb, usize)> = Vec::new();
    for (x, y) in points {
        let color = sheet.at(x, y);
        match counts.iter_mut().find(|(known, _)| *known == color) {
            Some((_, count)) => *count += 1,
            None => counts.push((color, 1)),
        }
    }
    counts.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    counts.into_iter().take(4).map(|(color, _)| color).collect()
}

/// The boxes of the connected parts that differ from the background, from top to bottom.
fn find_sprites(sheet: &Picture, background: &[Rgb]) -> Vec<Sprite> {
    let (width, height) = (sheet.width, sheet.height);
    let mut open: Vec<bool> = (sheet.rgb.iter())
        .map(|&color| {
            background
                .iter()
                .all(|&other| distance(color, other) > TOLERANCE)
        })
        .collect();
    let mut sprites = Vec::new();
    for start in 0..open.len() {
        if !std::mem::take(&mut open[start]) {
            continue;
        }
        let mut stack = vec![start];
        let (mut left, mut right) = (start % width, start % width);
        let (mut top, mut bottom) = (start / width, start / width);
        let mut pixels = 0;
        while let Some(place) = stack.pop() {
            let (x, y) = (place % width, place / width);
            pixels += 1;
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            let mut visit = |inside: bool, place: usize| {
                if inside && std::mem::take(&mut open[place]) {
                    stack.push(place);
                }
            };
            visit(x + 1 < width, place + 1);
            visit(x > 0, place.wrapping_sub(1));
            visit(y + 1 < height, place + width);
            visit(y > 0, place.wrapping_sub(width));
        }
        let sprite = Sprite {
            x: left,
            y: top,
            width: right - left + 1,
            height: bottom - top + 1,
        };
        let coverage = f64::from(pixels) / (width * height) as f64;
        if sprite.width >= MIN_SIZE && sprite.height >= MIN_SIZE && coverage <= MAX_COVERAGE {
            sprites.push(sprite);
        }
    }
    sprites.sort_by_key(|sprite| (sprite.y, sprite.x));
    sprites
}

/// Sprites that share at least half of their height form a row.
fn rows(mut sprites: Vec<Sprite>) -> Vec<Vec<Sprite>> {
    sprites.sort_by_key(|sprite| 2 * sprite.y + sprite.height);
    let mut rows: Vec<Vec<Sprite>> = Vec::new();
    let (mut top, mut bottom) = (0, 0);
    for sprite in sprites {
        let end = sprite.y + sprite.height;
        let shared = bottom.min(end).saturating_sub(top.max(sprite.y));
        let lower = sprite.height.min(bottom - top);
        match rows.last_mut() {
            Some(row) if 2 * shared >= lower => {
                row.push(sprite);
                top = top.min(sprite.y);
                bottom = bottom.max(end);
            }
            _ => {
                rows.push(vec![sprite]);
                (top, bottom) = (sprite.y, end);
            }
        }
    }
    for row in &mut rows {
        row.sort_by_key(|sprite| sprite.x);
    }
    rows
}

/// How much the sprites look like a sheet, 0 to 1: equal rows, equal sizes, a usual coverage.
fn confidence(rows: &[Vec<Sprite>], sheet: &Picture) -> f64 {
    let mut lengths: BTreeMap<usize, usize> = BTreeMap::new();
    for row in rows {
        *lengths.entry(row.len()).or_default() += 1;
    }
    let alike = lengths.values().max().copied().unwrap_or(0);
    let columns = alike as f64 / rows.len() as f64;

    let areas: Vec<f64> = (rows.iter().flatten())
        .map(|sprite| (sprite.width * sprite.height) as f64)
        .collect();
    let total: f64 = areas.iter().sum();
    let count = areas.len() as f64;
    let mean = total / count;
    let variance = areas.iter().map(|area| (area - mean).powi(2)).sum::<f64>() / count;
    let sizes = (1.0 - variance.sqrt() / mean * 2.0).max(0.0);

    let coverage = total / (sheet.width * sheet.height) as f64;
    let coverage = match coverage {
        0.15..=0.85 => 1.0,
        low if low < 0.15 => low / 0.15,
        high => (1.0 - (high - 0.85) / 0.15).max(0.0),
    };
    (columns + sizes + coverage) / 3.0
}

/// The sheet with a frame around each sprite, one colour per row.
fn preview(sheet: &Picture, rows: &[Vec<Sprite>]) -> Picture {
    const COLORS: [Rgb; 6] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [255, 0, 255],
        [0, 255, 255],
    ];
    let mut picture = sheet.clone();
    let mut alpha = vec![255; picture.rgb.len()];
    for (row, color) in rows.iter().zip(COLORS.iter().cycle()) {
        for sprite in row {
            for y in sprite.y..(sprite.y + sprite.height + 1).min(sheet.height) {
                for x in sprite.x..(sprite.x + sprite.width + 1).min(sheet.width) {
                    let (dx, dy) = (x - sprite.x, y - sprite.y);
                    let inside = dx.min(dy).min(sprite.width - dx).min(sprite.height - dy);
                    if inside < 2 {
                        picture.rgb[y * sheet.width + x] = *color;
                        alpha[y * sheet.width + x] = 180;
                    }
                }
            }
        }
    }
    picture.alpha = Some(alpha);
    picture
}

/// Rounded to four places, as Python's `round`.
pub fn round4(value: f64) -> f64 {
    format!("{value:.4}").parse().unwrap_or(value)
}

pub fn write_json(path: &Path, value: &serde_json::Value) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(at(folder))?;
    }
    std::fs::write(path, format!("{value:#}")).map_err(at(path))
}
