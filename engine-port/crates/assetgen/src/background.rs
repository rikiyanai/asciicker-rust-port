//! Background and reflection: every later stage knows only magenta as "nothing here".

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::io::Write;

use asciicker_viewer::sheet::{MAGENTA, Rgb};

use crate::Result;
use crate::picture::{Picture, distance, is_magenta};

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    /// Magenta that touches the edge of the picture.
    KeyColor,
    /// Transparent pixels, or the colour of the four corners.
    Auto,
    /// Nothing: keep the picture as it is.
    None,
}

impl Background {
    pub fn name(self) -> &'static str {
        match self {
            Self::KeyColor => "key_color",
            Self::Auto => "auto",
            Self::None => "none",
        }
    }
}

const ALPHA_LIMIT: u8 = 128;

/// Replaces a uniform background of a picture without transparency by magenta. Only a picture
/// with one dominant colour is left alone, it may be nothing but that colour.
pub fn replace_uniform(picture: &mut Picture) {
    let mut counts: HashMap<Rgb, (usize, Reverse<usize>)> = HashMap::new();
    let mut samples = 0;
    for y in (0..picture.height).step_by(10) {
        for x in (0..picture.width).step_by(10) {
            let first = (0, Reverse(samples));
            counts.entry(picture.at(x, y)).or_insert(first).0 += 1;
            samples += 1;
        }
    }
    // Of equally frequent colours the one that comes first.
    let Some((dominant, (count, _))) = counts.into_iter().max_by_key(|&(_, rank)| rank) else {
        return;
    };
    let from_magenta = distance(dominant, MAGENTA);
    let solid = count * 100 >= samples * 90 && from_magenta > 50;
    let corner = picture.at(0, 0);
    if from_magenta > 30 && !solid && distance(corner, dominant) < 30 {
        for color in &mut picture.rgb {
            if distance(*color, corner) <= 15 {
                *color = MAGENTA;
            }
        }
    }
}

/// Makes the background magenta and drops the transparency.
pub fn align(
    picture: Picture,
    background: Background,
    transparency: bool,
    out: &mut dyn Write,
) -> Result<Picture> {
    if background == Background::None {
        return Ok(Picture {
            alpha: None,
            ..picture
        });
    }
    let see_through = (picture.alpha.iter().flatten()).any(|&alpha| alpha < ALPHA_LIMIT);
    if see_through && (background == Background::Auto || transparency) {
        writeln!(
            out,
            "   ✓ Background aligned to magenta (mode=alpha, threshold={ALPHA_LIMIT})"
        )?;
        return Ok(by_alpha(picture));
    }
    let detected = match background {
        Background::Auto => corner_color(&picture),
        _ => None,
    };
    if let Some((key, tolerance)) = detected {
        writeln!(
            out,
            "   Note: Auto-detected background color {} from corners (tolerance={tolerance}).",
            tuple(key)
        )?;
    }
    let (key, tolerance) = detected.unwrap_or((MAGENTA, 8));
    let picture = by_color(picture, key, tolerance);
    writeln!(
        out,
        "   ✓ Background aligned to magenta (mode=key_color, key={}, tol={tolerance})",
        tuple(key)
    )?;
    Ok(picture)
}

fn tuple([r, g, b]: Rgb) -> String {
    format!("({r}, {g}, {b})")
}

/// Makes transparent pixels magenta and drops the transparency.
pub fn by_alpha(mut picture: Picture) -> Picture {
    let alpha = picture.alpha.take().unwrap_or_default();
    for (color, alpha) in picture.rgb.iter_mut().zip(alpha) {
        if alpha < ALPHA_LIMIT {
            *color = MAGENTA;
        }
    }
    picture
}

/// Fills from the edge, so that the same colour inside a sprite stays.
fn by_color(mut picture: Picture, key: Rgb, tolerance: u32) -> Picture {
    picture.alpha = None;
    let (width, height) = (picture.width, picture.height);
    let mut open: Vec<bool> = (picture.rgb.iter())
        .map(|&color| distance(color, key) <= tolerance)
        .collect();
    let mut queue = VecDeque::new();
    let mut visit = |x: usize, y: usize, queue: &mut VecDeque<_>| {
        if std::mem::take(&mut open[y * width + x]) {
            queue.push_back((x, y));
        }
    };
    for x in 0..width {
        visit(x, 0, &mut queue);
        visit(x, height - 1, &mut queue);
    }
    for y in 0..height {
        visit(0, y, &mut queue);
        visit(width - 1, y, &mut queue);
    }
    while let Some((x, y)) = queue.pop_front() {
        picture.rgb[y * width + x] = MAGENTA;
        if y > 0 {
            visit(x, y - 1, &mut queue);
        }
        if y + 1 < height {
            visit(x, y + 1, &mut queue);
        }
        if x > 0 {
            visit(x - 1, y, &mut queue);
        }
        if x + 1 < width {
            visit(x + 1, y, &mut queue);
        }
    }
    picture
}

/// The common colour of the corners and how far they lie from it, if they are alike.
fn corner_color(picture: &Picture) -> Option<(Rgb, u32)> {
    let (right, bottom) = (picture.width - 1, picture.height - 1);
    let corners = [(0, 0), (right, 0), (0, bottom), (right, bottom)].map(|(x, y)| picture.at(x, y));
    if corners
        .iter()
        .any(|&corner| distance(corner, corners[0]) > 50)
    {
        return None;
    }
    let mean = std::array::from_fn(|channel| {
        (corners
            .iter()
            .map(|corner| u32::from(corner[channel]))
            .sum::<u32>()
            / 4) as u8
    });
    let spread = corners.iter().map(|&corner| distance(corner, mean)).max()?;
    Some((mean, (spread + 5).clamp(8, 50)))
}

/// The picture with its reflection, a darker copy, on the right.
pub fn with_reflection(picture: &Picture) -> Picture {
    let mut dark = picture.clone();
    for color in &mut dark.rgb {
        *color = if is_magenta(*color) {
            MAGENTA
        } else {
            color.map(|channel| channel / 2)
        };
    }
    let mut both = Picture::new(picture.width * 2, picture.height, MAGENTA);
    both.paste(picture, 0, 0);
    both.paste(&dark, picture.width, 0);
    both
}
