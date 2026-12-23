//! Where the frames of a sheet are, what is in them, and how much an animation flickers and
//! drifts.

use asciicker_viewer::sheet::{Atlas, Sheet};
use asciicker_viewer::{Error, Result};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Serialize;

use crate::picture::{FIRST_DRAWN, GLYPH, View};

/// Colors up to this brightness count as nothing.
const DARK: u8 = 8;
/// Smaller steps of the middle of a frame do not count.
const STILL: f64 = 0.05;
const MAX_PIXELS: usize = 1 << 26;

/// What the sheet says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Metadata {
    pub angles: usize,
    pub projs: usize,
    pub anims: Vec<usize>,
}

impl From<Atlas> for Metadata {
    fn from(atlas: Atlas) -> Self {
        Self {
            angles: atlas.angles,
            projs: atlas.projections,
            anims: atlas.animations,
        }
    }
}

/// The grid of frames. A sheet without animations is a single frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid {
    pub angles: usize,
    /// All frames, and all reflections of them if there are any.
    pub columns: usize,
    /// Width and height of a frame in cells.
    pub frame: [usize; 2],
    projections: usize,
    animations: Vec<usize>,
}

/// Which frame of an animation. Numbers beyond the last one start again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    pub animation: i64,
    pub frame: i64,
    pub angle: i64,
    /// Above 0 for the reflection.
    pub projection: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Frame {
    pub anim_idx: usize,
    pub anim_start: usize,
    pub anim_length: usize,
    pub frame_local: usize,
    pub frame_global: usize,
    pub frame_column: usize,
    pub angle_idx: usize,
    pub proj: usize,
    /// Left, top, width and height.
    pub cell_rect: [usize; 4],
    pub pixel_rect: [usize; 4],
}

impl Grid {
    pub fn of(sheet: &Sheet) -> Result<Self> {
        let atlas = sheet.atlas();
        let atlas = atlas.filter(|_| sheet.layers.len() > 1);
        let atlas = atlas.ok_or_else(|| Error("No XP loaded".into()))?;
        let mut animations = atlas.animations;
        if animations.is_empty() {
            animations.push(1);
        }
        let columns = animations.iter().sum::<usize>() * atlas.projections;
        let size = &sheet.layers[1];
        let frame = [size.width / columns, size.height / atlas.angles];
        if frame.contains(&0) {
            return Err(Error("Invalid cell geometry".into()));
        }
        Ok(Self {
            angles: atlas.angles,
            columns,
            frame,
            projections: atlas.projections,
            animations,
        })
    }

    pub fn find(&self, place: Place) -> Frame {
        let animation = usize::try_from(place.animation).unwrap_or(0);
        let anim_idx = if animation < self.animations.len() {
            animation
        } else {
            0
        };
        let anim_start = self.animations[..anim_idx].iter().sum();
        let anim_length = self.animations[anim_idx];
        let frame_local = place.frame.rem_euclid(anim_length as i64) as usize;
        let frame_global = anim_start + frame_local;
        let angle_idx = place.angle.rem_euclid(self.angles as i64) as usize;
        let proj = usize::from(place.projection > 0 && self.projections > 1);
        let frame_column = frame_global + proj * self.columns / self.projections;
        let [w, h] = self.frame;
        let cell_rect = [frame_column * w, angle_idx * h, w, h];
        Frame {
            anim_idx,
            anim_start,
            anim_length,
            frame_local,
            frame_global,
            frame_column,
            angle_idx,
            proj,
            cell_rect,
            pixel_rect: cell_rect.map(|v| v * GLYPH),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CellMetrics {
    pub active_cells: usize,
    pub active_ratio: f64,
    /// Left, top, right and bottom cell.
    pub bbox: Option<[usize; 4]>,
    pub centroid: Option<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PixelMetrics {
    pub active_pixels: usize,
    pub active_pixel_ratio: f64,
    pub pixel_energy: f64,
    pub pixel_centroid: Option<[f64; 2]>,
}

/// A frame with everything that is known about it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub frame: Frame,
    pub metrics: CellMetrics,
    pub pixel_metrics: PixelMetrics,
    #[serde(flatten)]
    pub image: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Image {
    pub image_png_b64: String,
    pub image_size: [usize; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sequence {
    pub anim_idx: usize,
    pub angle_idx: usize,
    pub proj: usize,
    pub anim_length: usize,
    pub frames: Vec<Report>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    pub anim_idx: usize,
    pub angle_idx: usize,
    pub proj: usize,
    pub anim_length: usize,
    pub counts: Vec<usize>,
    pub active_ratios: Vec<f64>,
    pub pixel_counts: Vec<usize>,
    pub pixel_energy: Vec<f64>,
    pub centroid_x: Vec<Option<f64>>,
    pub centroid_dx: Vec<f64>,
    pub flash_threshold: usize,
    /// Frames with almost nothing in them.
    pub flashing_frames: Vec<usize>,
    pub left_steps: usize,
    pub right_steps: usize,
    pub drift_score: f64,
}

/// A sheet and how it looks.
#[derive(Debug, Clone, Copy)]
pub struct Preview<'a> {
    pub view: View<'a>,
}

impl Preview<'_> {
    fn cells(&self, [left, top, w, h]: [usize; 4]) -> CellMetrics {
        let layers = &self.view.sheet.layers;
        let layer = layers.get(FIRST_DRAWN).unwrap_or(&layers[1]);
        let cells = (0..h).flat_map(|y| (0..w).map(move |x| [x, y]));
        let active: Vec<[usize; 2]> = cells
            .filter(|[x, y]| {
                let cell = layer.get(left + x, top + y);
                cell.is_some_and(|cell| ![0, 32].contains(&cell.glyph))
            })
            .collect();
        let axis = |i: usize| active.iter().map(move |at| at[i]);
        let middle = |i| axis(i).sum::<usize>() as f64 / active.len() as f64;
        let edges = || {
            Some([
                axis(0).min()?,
                axis(1).min()?,
                axis(0).max()?,
                axis(1).max()?,
            ])
        };
        CellMetrics {
            active_cells: active.len(),
            active_ratio: active.len() as f64 / (w * h) as f64,
            bbox: edges(),
            centroid: (!active.is_empty()).then(|| [middle(0), middle(1)]),
        }
    }

    fn pixels(&self, [left, top, w, h]: [usize; 4]) -> PixelMetrics {
        let (mut active, mut energy, mut sum) = (0, 0.0, [0.0; 2]);
        for y in 0..h {
            for x in 0..w {
                let color = self.view.get(left + x, top + y).unwrap_or_default();
                let light = color.into_iter().max().unwrap_or(0);
                if light > DARK {
                    let light = f64::from(light);
                    active += 1;
                    energy += light;
                    sum[0] += x as f64 * light;
                    sum[1] += y as f64 * light;
                }
            }
        }
        PixelMetrics {
            active_pixels: active,
            active_pixel_ratio: active as f64 / (w * h) as f64,
            pixel_energy: energy,
            pixel_centroid: (energy > 0.0).then(|| sum.map(|v| v / energy)),
        }
    }

    /// Everything about a frame, with an image in which its pixels are `scale` times as large.
    pub fn report(&self, place: Place, scale: Option<usize>) -> Result<Report> {
        let frame = Grid::of(self.view.sheet)?.find(place);
        let [x, y, w, h] = frame.pixel_rect;
        let image = match scale {
            None => None,
            Some(scale) => {
                let size = [w, h].map(|v| v.saturating_mul(scale));
                if size[0].saturating_mul(size[1]) > MAX_PIXELS {
                    return Err(Error(format!("scale {scale} is too large")));
                }
                let png = self.view.part([x, y], [w, h], size).png()?;
                Some(Image {
                    image_png_b64: BASE64_STANDARD.encode(png),
                    image_size: size,
                })
            }
        };
        Ok(Report {
            metrics: self.cells(frame.cell_rect),
            pixel_metrics: self.pixels(frame.pixel_rect),
            frame,
            image,
        })
    }

    pub fn sequence(&self, place: Place, scale: Option<usize>) -> Result<Sequence> {
        let first = Grid::of(self.view.sheet)?.find(place);
        let frames = 0..first.anim_length as i64;
        Ok(Sequence {
            anim_idx: first.anim_idx,
            angle_idx: first.angle_idx,
            proj: first.proj,
            anim_length: first.anim_length,
            frames: frames
                .map(|frame| self.report(Place { frame, ..place }, scale))
                .collect::<Result<_>>()?,
        })
    }

    pub fn analyze(&self, place: Place) -> Result<Analysis> {
        let sequence = self.sequence(place, None)?;
        let frames = &sequence.frames;
        let pixel_counts: Vec<usize> = frames
            .iter()
            .map(|frame| frame.pixel_metrics.active_pixels)
            .collect();
        let mut filled: Vec<usize> = pixel_counts.iter().copied().filter(|&n| n > 0).collect();
        filled.sort_unstable();
        let flash_threshold = filled.get(filled.len() / 2).map_or(0, |n| (n / 4).max(1));
        let centroid_x: Vec<Option<f64>> = frames
            .iter()
            .map(|frame| frame.pixel_metrics.pixel_centroid.map(|[x, _]| x))
            .collect();
        let known: Vec<f64> = centroid_x.iter().copied().flatten().collect();
        let centroid_dx: Vec<f64> = known.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let left_steps = centroid_dx.iter().filter(|&&dx| dx < -STILL).count();
        let right_steps = centroid_dx.iter().filter(|&&dx| dx > STILL).count();
        let drift = left_steps as f64 - right_steps as f64;
        Ok(Analysis {
            anim_idx: sequence.anim_idx,
            angle_idx: sequence.angle_idx,
            proj: sequence.proj,
            anim_length: sequence.anim_length,
            counts: frames.iter().map(|f| f.metrics.active_cells).collect(),
            active_ratios: frames.iter().map(|f| f.metrics.active_ratio).collect(),
            pixel_energy: frames
                .iter()
                .map(|f| f.pixel_metrics.pixel_energy)
                .collect(),
            flashing_frames: (0..pixel_counts.len())
                .filter(|&i| pixel_counts[i] <= flash_threshold)
                .collect(),
            pixel_counts,
            centroid_x,
            flash_threshold,
            left_steps,
            right_steps,
            drift_score: drift / centroid_dx.len().max(1) as f64,
            centroid_dx,
        })
    }
}
