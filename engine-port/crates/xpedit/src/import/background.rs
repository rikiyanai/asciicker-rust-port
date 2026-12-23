//! Finding the background of an image and making it magenta, the color that is not drawn.

use std::collections::VecDeque;

use asciicker_viewer::sheet::{MAGENTA, Rgb};
use image::{DynamicImage, GenericImageView};

use super::{MIN_ALPHA, by_frequency, distance, visible_pixels};
use crate::picture::Picture;

const SAMPLE_STEP: usize = 10;

pub fn remove(image: &DynamicImage) -> Picture {
    let has_alpha = image.color().has_alpha();
    let mut picture = visible_pixels(image);
    if has_alpha && image.pixels().any(|(_, _, pixel)| pixel.0[3] < MIN_ALPHA) {
        return picture;
    }
    if !has_alpha {
        remove_frequent_color(&mut picture);
    }
    let (key, tolerance) = corner_color(&picture).unwrap_or((MAGENTA, 8));
    remove_from_border(&mut picture, key, tolerance);
    picture
}

/// The most frequent color is the background if it is also in the upper left corner. Only a
/// sprite that fills almost the whole image is left alone.
fn remove_frequent_color(picture: &mut Picture) {
    let [w, h] = picture.size;
    let samples: Vec<Rgb> = (0..h)
        .step_by(SAMPLE_STEP)
        .flat_map(|y| (0..w).step_by(SAMPLE_STEP).map(move |x| (x, y)))
        .filter_map(|(x, y)| picture.get(x, y))
        .collect();
    let count = samples.len();
    let (color, frequency) = by_frequency(samples)[0];
    let from_magenta = distance(color, MAGENTA);
    let is_whole_image = 10 * frequency >= 9 * count && from_magenta > 50;
    let corner = picture.pixels[0];
    if from_magenta > 30 && !is_whole_image && distance(corner, color) < 30 {
        for pixel in &mut picture.pixels {
            if distance(*pixel, corner) <= 15 {
                *pixel = MAGENTA;
            }
        }
    }
}

/// The mean of the corners, if they are similar, and how far a pixel may be from it.
fn corner_color(picture: &Picture) -> Option<(Rgb, i32)> {
    let [right, bottom] = picture.size.map(|size| size - 1);
    let corners = [(0, 0), (right, 0), (0, bottom), (right, bottom)]
        .map(|(x, y)| picture.get(x, y).unwrap_or(MAGENTA));
    if corners
        .iter()
        .any(|&corner| distance(corner, corners[0]) > 50)
    {
        return None;
    }
    let mean = |i: usize| {
        corners
            .iter()
            .map(|corner| u32::from(corner[i]))
            .sum::<u32>()
            / 4
    };
    let mean = [0, 1, 2].map(|i| mean(i) as u8);
    let farthest = corners.iter().map(|&corner| distance(corner, mean)).max()?;
    Some((mean, (farthest + 5).clamp(8, 50)))
}

/// What is connected with the border and has about this color.
fn remove_from_border(picture: &mut Picture, key: Rgb, tolerance: i32) {
    let [w, h] = picture.size;
    let mut is_open: Vec<bool> = picture
        .pixels
        .iter()
        .map(|&color| distance(color, key) <= tolerance)
        .collect();
    let border = (0..w)
        .flat_map(|x| [(x, 0), (x, h - 1)])
        .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]));
    let mut queue: VecDeque<(usize, usize)> = border.collect();
    while let Some((x, y)) = queue.pop_front() {
        if x < w && y < h && std::mem::take(&mut is_open[y * w + x]) {
            picture.set(x, y, MAGENTA);
            queue.extend([
                (x + 1, y),
                (x, y + 1),
                (x.wrapping_sub(1), y),
                (x, y.wrapping_sub(1)),
            ]);
        }
    }
}
