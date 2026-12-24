//! Painting of all materials at once, by the slope or height of the terrain.

use asciicker_sim::a3d::{HEIGHT_CELLS, VISUAL_CELLS};

use crate::brush::Paint;
use crate::document::Document;
use crate::terrain::Heights;

/// Distance in height cells in which slopes are measured.
const SLOPE_STEP: f64 = 0.25;

/// Which cells to paint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    /// At least this many units of height per height cell.
    Steeper(f64),
    /// Heights from the first to the second.
    Height(f64, f64),
}

impl Rule {
    /// `x` and `y` are in height cells.
    fn matches(self, heights: &Heights, x: f64, y: f64) -> bool {
        match self {
            Self::Steeper(slope) => {
                let at = |dx: f64, dy: f64| sample(heights, x + dx, y + dy);
                let step = SLOPE_STEP;
                let dx = (at(step, 0.0) - at(-step, 0.0)) / (2.0 * step);
                let dy = (at(0.0, step) - at(0.0, -step)) / (2.0 * step);
                (dx * dx + dy * dy).sqrt() >= slope
            }
            Self::Height(low, high) => (low..=high).contains(&sample(heights, x, y)),
        }
    }
}

/// Height at a place of a patch, given in height cells, smoothed between the corners.
pub fn sample(heights: &Heights, x: f64, y: f64) -> f64 {
    let split = |v: f64| {
        let v = v.clamp(0.0, HEIGHT_CELLS as f64);
        let cell = v.floor() as usize;
        (cell, (cell + 1).min(HEIGHT_CELLS), v - cell as f64)
    };
    let ((x0, x1, tx), (y0, y1, ty)) = (split(x), split(y));
    let along = |y: usize| f64::from(heights[y][x0]) * (1.0 - tx) + f64::from(heights[y][x1]) * tx;
    along(y0) * (1.0 - ty) + along(y1) * ty
}

/// The middle of a visual cell in height cells.
pub fn middle(cell: usize) -> f64 {
    (cell as f64 + 0.5) * HEIGHT_CELLS as f64 / VISUAL_CELLS as f64
}

impl Document {
    /// Height at a place of the world, smoothed between the corners of the height cells.
    pub fn smooth_height(&self, x: f64, y: f64) -> Option<f64> {
        let size = VISUAL_CELLS as f64;
        let patch = |v: f64| (v / size).floor() as i32;
        let id = self.terrain.get(patch(x), patch(y))?;
        let cell = |v: f64| v.rem_euclid(size) * HEIGHT_CELLS as f64 / size;
        Some(sample(&self.terrain.patch(id).height, cell(x), cell(y)))
    }

    fn edit_all_visuals(&mut self, edit: impl Fn(&Heights, usize, usize, u16) -> u16) {
        self.grouped(|document| {
            for id in document.terrain.ids() {
                let patch = document.terrain.patch(id);
                let mut new = patch.visual;
                for (v, row) in new.iter_mut().enumerate() {
                    for (u, visual) in row.iter_mut().enumerate() {
                        *visual = edit(&patch.height, u, v, *visual);
                    }
                }
                if new != patch.visual {
                    document.edit_visuals(id, |visuals| *visuals = new);
                }
            }
        });
    }

    /// Raise the cells that match. With `overwrite` those that do not match are lowered.
    pub fn elevate_by(&mut self, rule: Rule, overwrite: bool) {
        self.edit_all_visuals(|heights, u, v, old| {
            let matches = rule.matches(heights, middle(u), middle(v));
            if matches || overwrite {
                Paint::Elevation(matches).apply(old)
            } else {
                old
            }
        });
    }

    pub fn clear_elevation(&mut self) {
        self.edit_all_visuals(|_, _, _, old| Paint::Elevation(false).apply(old));
    }

    /// Give the cells that match a material. Without `overwrite` only those with material 0
    /// or 2, the grounds of maps. C++ has that choice, but ignores it.
    pub fn texture_by(&mut self, rule: Rule, material: u8, overwrite: bool) {
        self.edit_all_visuals(|heights, u, v, old| {
            let free = overwrite || matches!(old & 0xff, 0 | 2);
            if free && rule.matches(heights, middle(u), middle(v)) {
                Paint::Material(material).apply(old)
            } else {
                old
            }
        });
    }
}
