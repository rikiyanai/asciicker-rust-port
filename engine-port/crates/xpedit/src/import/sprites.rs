//! Finding the sprites in an image and making frames of the same size of them.

use asciicker_viewer::sheet::{MAGENTA, Rgb};

use super::{MAX_DIGIT, by_frequency, distance};
use crate::picture::Picture;

const TOLERANCE: i32 = 30;
/// Smaller spots are not sprites.
const MIN_SIZE: usize = 8;
/// What covers more of the image is not a sprite either.
const MAX_COVERAGE: f64 = 0.9;
const MIN_CONFIDENCE: f64 = 0.5;

pub struct Frames {
    pub angles: usize,
    /// Of one angle, without reflections.
    pub count: usize,
    /// By angles; the second half of each angle are reflections.
    pub frames: Vec<Picture>,
}

#[derive(Debug, Clone, Copy)]
struct Spot {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pixels: usize,
}

/// The frames of an image that has the reflections in its right half. If there are no regular
/// rows of sprites, the whole image is one frame.
pub fn find(picture: &Picture) -> Frames {
    let mut spots = find_spots(picture, &border_colors(picture));
    if spots.is_empty() {
        spots = find_spots(picture, &picture.pixels[..1]);
    }
    let rows = into_rows(spots);
    let count = rows.first().map_or(0, Vec::len);
    let is_regular = rows.iter().all(|row| row.len() == count)
        && count > 0
        && count.is_multiple_of(2)
        && count / 2 <= MAX_DIGIT
        && rows.len() <= MAX_DIGIT;
    if is_regular && confidence(&rows, picture.size) >= MIN_CONFIDENCE {
        let spots = rows.concat();
        let size = [
            spots.iter().map(|spot| spot.w).max().unwrap_or(1),
            spots.iter().map(|spot| spot.h).max().unwrap_or(1),
        ];
        return Frames {
            angles: rows.len(),
            count: count / 2,
            frames: spots.iter().map(|spot| cut(picture, spot, size)).collect(),
        };
    }
    let size = [picture.size[0] / 2, picture.size[1]];
    Frames {
        angles: 1,
        count: 1,
        frames: [0, size[0]]
            .map(|x| picture.part([x, 0], size, size))
            .into(),
    }
}

/// The spot in the middle of a frame.
fn cut(picture: &Picture, spot: &Spot, size: [usize; 2]) -> Picture {
    let mut frame = Picture::new(size, MAGENTA);
    let [left, top] = [(size[0] - spot.w) / 2, (size[1] - spot.h) / 2];
    for y in 0..spot.h {
        for x in 0..spot.w {
            let color = picture.get(spot.x + x, spot.y + y).unwrap_or(MAGENTA);
            frame.set(left + x, top + y, color);
        }
    }
    frame
}

/// The four most frequent colors in some places of the border.
fn border_colors(picture: &Picture) -> Vec<Rgb> {
    let [w, h] = picture.size;
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    let rows = (0..w)
        .step_by((w / 8).max(1))
        .flat_map(|x| [(x, 0), (x, h - 1)]);
    let columns = (0..h)
        .step_by((h / 8).max(1))
        .flat_map(|y| [(0, y), (w - 1, y)]);
    let places = corners.into_iter().chain(rows).chain(columns);
    let colors = by_frequency(places.filter_map(|(x, y)| picture.get(x, y)));
    colors.into_iter().take(4).map(|(color, _)| color).collect()
}

/// Connected pixels that have none of the colors of the background.
fn find_spots(picture: &Picture, background: &[Rgb]) -> Vec<Spot> {
    let [w, h] = picture.size;
    let mut is_open: Vec<bool> = picture
        .pixels
        .iter()
        .map(|&color| {
            background
                .iter()
                .all(|&other| distance(color, other) > TOLERANCE)
        })
        .collect();
    let mut spots = Vec::new();
    for start in 0..w * h {
        if !is_open[start] {
            continue;
        }
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        let mut pixels = 0;
        let mut stack = vec![(start % w, start / w)];
        while let Some((x, y)) = stack.pop() {
            if x < w && y < h && std::mem::take(&mut is_open[y * w + x]) {
                (left, top) = (left.min(x), top.min(y));
                (right, bottom) = (right.max(x), bottom.max(y));
                pixels += 1;
                stack.extend([
                    (x + 1, y),
                    (x, y + 1),
                    (x.wrapping_sub(1), y),
                    (x, y.wrapping_sub(1)),
                ]);
            }
        }
        spots.push(Spot {
            x: left,
            y: top,
            w: right - left + 1,
            h: bottom - top + 1,
            pixels,
        });
    }
    spots.retain(|spot| {
        spot.w >= MIN_SIZE
            && spot.h >= MIN_SIZE
            && spot.pixels as f64 / (w * h) as f64 <= MAX_COVERAGE
    });
    spots
}

/// Spots are in the same row if they overlap by half of the lower one.
fn into_rows(mut spots: Vec<Spot>) -> Vec<Vec<Spot>> {
    spots.sort_by_key(|spot| (2 * spot.y + spot.h, spot.y, spot.x));
    let mut rows: Vec<Vec<Spot>> = Vec::new();
    let (mut top, mut bottom) = (0, 0);
    for spot in spots {
        let end = spot.y + spot.h;
        let common = bottom.min(end).saturating_sub(top.max(spot.y));
        match rows.last_mut() {
            Some(row) if 2 * common >= spot.h.min(bottom - top) => {
                row.push(spot);
                (top, bottom) = (top.min(spot.y), bottom.max(end));
            }
            _ => {
                rows.push(vec![spot]);
                (top, bottom) = (spot.y, end);
            }
        }
    }
    for row in &mut rows {
        row.sort_by_key(|spot| spot.x);
    }
    rows
}

/// From 0 to 1: rows of the same length, spots of the same size, and neither crowded nor lost
/// in the image.
fn confidence(rows: &[Vec<Spot>], [w, h]: [usize; 2]) -> f64 {
    let lengths = rows.iter().map(Vec::len);
    let same = lengths
        .clone()
        .map(|length| lengths.clone().filter(|&other| other == length).count());
    let regular = same.max().unwrap_or(0) as f64 / rows.len() as f64;

    let areas: Vec<f64> = rows
        .iter()
        .flatten()
        .map(|spot| (spot.w * spot.h) as f64)
        .collect();
    let total: f64 = areas.iter().sum();
    let mean = total / areas.len() as f64;
    let variance = areas.iter().map(|area| (area - mean).powi(2)).sum::<f64>() / areas.len() as f64;
    let similar = (1.0 - variance.sqrt() / mean * 2.0).max(0.0);

    let coverage = total / (w * h) as f64;
    let covered = match coverage {
        _ if coverage < 0.15 => coverage / 0.15,
        _ if coverage <= 0.85 => 1.0,
        _ => (1.0 - (coverage - 0.85) / 0.15).max(0.0),
    };
    (regular + similar + covered) / 3.0
}
