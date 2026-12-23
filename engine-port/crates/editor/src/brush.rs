//! The brushes for heights and materials, and how a stroke of the mouse uses them.

use std::f64::consts::PI;

use asciicker_sim::a3d::{HEIGHT_CELLS, VISUAL_CELLS};

use crate::document::Document;
use crate::math::{FastRand, HEIGHT_SCALE};
use crate::terrain::{Heights, PatchId, Visuals};

/// A stroke puts a stamp down each time it has gone this part of the radius.
const SPACING: f64 = 0.5;
/// Size of a height cell in the world.
const CELL: f64 = VISUAL_CELLS as f64 / HEIGHT_CELLS as f64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Gaussian,
    Square,
    Noise,
}

/// Which heights a material brush paints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
    From(f64),
    Below(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Material(u8),
    /// The bit that raises a cell to the next row of its material.
    Elevation(bool),
}

impl Paint {
    pub fn apply(self, visual: u16) -> u16 {
        match self {
            Self::Material(id) => visual & 0xff00 | u16::from(id),
            Self::Elevation(up) => visual & 0x7fff | u16::from(up) << 15,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Brush {
    pub shape: Shape,
    pub radius: f32,
    /// How much a stamp raises the terrain, or how much it smooths. Negative ones lower or
    /// sharpen.
    pub strength: f32,
    /// Raise or lower only up to this height.
    pub limit: Option<i32>,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            shape: Shape::Gaussian,
            radius: 20.0,
            strength: 0.1,
            limit: None,
        }
    }
}

impl Brush {
    /// Height in the middle of a stamp. C++ calculates it as float.
    fn peak(&self) -> f64 {
        f64::from(self.strength * self.radius * HEIGHT_SCALE as f32)
    }

    fn falloff(&self, distance: f64) -> f64 {
        0.5 + 0.5 * (distance / f64::from(self.radius) * PI).cos()
    }
}

impl Document {
    /// Raise or lower the terrain around (x, y).
    pub fn sculpt(&mut self, brush: &Brush, x: f64, y: f64, random: &mut FastRand) {
        let new = self.sculpted(brush, x, y, random);
        self.grouped(|document| {
            for (id, new) in new {
                document.edit_heights(id, |heights| *heights = new);
            }
        });
    }

    /// The patches that sculpting around (x, y) would change.
    pub fn sculpted(
        &self,
        brush: &Brush,
        x: f64,
        y: f64,
        random: &mut FastRand,
    ) -> Vec<(PatchId, Heights)> {
        let peak = brush.peak();
        if peak.abs() < 0.499 {
            return Vec::new();
        }
        let radius = f64::from(brush.radius);
        let radius2 = f64::from(brush.radius * brush.radius);
        let mut changed = self.terrain.in_circle(x, y, radius * 1.5);
        changed.retain(|&id| {
            let (low, high) = self.terrain.limits(id);
            !(high == 0 && peak < 0.0 || low == 0xffff && peak > 0.0)
        });
        let changed = changed.into_iter().map(|id| {
            let (px, py) = corner(self, id);
            let mut heights = self.terrain.patch(id).height;
            for (hy, row) in heights.iter_mut().enumerate() {
                let dy = py + CELL * hy as f64 - y;
                for (hx, height) in row.iter_mut().enumerate() {
                    let dx = px + CELL * hx as f64 - x;
                    let distance = (dx * dx + dy * dy).sqrt();
                    let part = match brush.shape {
                        Shape::Square => {
                            f64::from(u8::from(dx * dx < radius2 && dy * dy < radius2))
                        }
                        _ if distance >= radius => 0.0,
                        Shape::Gaussian => brush.falloff(distance),
                        Shape::Noise => {
                            brush.falloff(distance) * (f64::from(random.draw() & 255) / 255.0)
                        }
                    };
                    let by = (part * part * peak).round() as i32;
                    *height = raised((*height).into(), by, brush.limit);
                }
            }
            (id, heights)
        });
        changed.collect()
    }

    /// Smooth the terrain around (x, y), or sharpen it with a negative strength.
    pub fn smooth(&mut self, brush: &Brush, x: f64, y: f64) {
        if brush.peak().abs() < 0.499 {
            return;
        }
        let radius = f64::from(brush.radius);
        // Around the middle, in patches.
        let size = 4 * (brush.radius / VISUAL_CELLS as f32).ceil() as usize + 2;
        let first = |v: f64| (v / VISUAL_CELLS as f64 - 0.5 * size as f64).floor() as i32;
        let (left, low) = (first(x), first(y));
        let mut patches = vec![None; size * size];
        for id in self.terrain.in_circle(x, y, 2.0 * radius) {
            let patch = self.terrain.patch(id);
            let (px, py) = ((patch.x - left) as usize, (patch.y - low) as usize);
            patches[px + py * size] = Some(id);
        }
        let width = size * HEIGHT_CELLS;
        let samples: Vec<Option<u16>> = (0..width * width)
            .map(|i| {
                let (hx, hy) = (i % width, i / width);
                let id = patches[hx / HEIGHT_CELLS + hy / HEIGHT_CELLS * size]?;
                Some(self.terrain.patch(id).height[hy % HEIGHT_CELLS][hx % HEIGHT_CELLS])
            })
            .collect();
        let reach = (brush.radius * HEIGHT_CELLS as f32 / VISUAL_CELLS as f32).floor() as usize;
        let weights = |first: i32, middle: f64| -> Vec<f64> {
            let corner = f64::from(first * VISUAL_CELLS as i32);
            let weight = |i| {
                let distance = (i as f64 * CELL + corner - middle) / radius;
                (-distance * distance * 3.0).exp()
            };
            (0..width).map(weight).collect()
        };
        let along_x = weights(left, x);
        let along_y = weights(low, y);
        let mut rows = vec![None; width * width];
        for hy in 0..width {
            for hx in reach..width - reach {
                rows[hx + hy * width] =
                    mean((hx - reach..hx + reach).map(|i| (samples[i + hy * width], along_x[i])));
            }
        }
        let mut smooth = vec![None; width * width];
        for hy in reach..width - reach {
            for hx in reach..width - reach {
                smooth[hx + hy * width] =
                    mean((hy - reach..hy + reach).map(|i| (rows[hx + i * width], along_y[i])));
            }
        }
        self.grouped(|document| {
            let inner = size / 4..size - size / 4;
            for py in inner.clone() {
                for px in inner.clone() {
                    let Some(id) = patches[px + size * py] else {
                        continue;
                    };
                    let (cx, cy) = corner(document, id);
                    document.edit_heights(id, |heights| {
                        for (sy, row) in heights.iter_mut().enumerate() {
                            for (sx, height) in row.iter_mut().enumerate() {
                                let dx = cx + sx as f64 * CELL - x;
                                let dy = cy + sy as f64 * CELL - y;
                                let distance = (dx * dx + dy * dy).sqrt();
                                let (hx, hy) = (HEIGHT_CELLS * px + sx, HEIGHT_CELLS * py + sy);
                                // C++ has -1 where a tiny brush finds no mean.
                                let Some(goal) = smooth[hx + hy * width].map(f64::from) else {
                                    continue;
                                };
                                if distance >= radius {
                                    continue;
                                }
                                let falloff = brush.falloff(distance);
                                let part = falloff * (falloff * f64::from(brush.strength));
                                let old = f64::from(*height);
                                *height = if part < 0.0 {
                                    let by = (part * (goal - old)).round() as i32;
                                    raised((*height).into(), by, None)
                                } else {
                                    (old * (1.0 - part) + goal * part).round() as u16
                                };
                            }
                        }
                    });
                }
            }
        });
    }

    /// Paint the materials around (x, y).
    pub fn paint(
        &mut self,
        paint: Paint,
        brush: &Brush,
        limit: Option<Limit>,
        [x, y]: [f64; 2],
        random: &mut FastRand,
    ) {
        let new = self.painted(paint, brush, limit, [x, y], random);
        self.grouped(|document| {
            for (id, new) in new {
                document.edit_visuals(id, |visuals| *visuals = new);
            }
        });
    }

    /// The patches that painting around (x, y) would change.
    pub fn painted(
        &self,
        paint: Paint,
        brush: &Brush,
        limit: Option<Limit>,
        [x, y]: [f64; 2],
        random: &mut FastRand,
    ) -> Vec<(PatchId, Visuals)> {
        let radius = f64::from(brush.radius);
        let near = self.terrain.in_circle(x, y, radius * 1.5).into_iter();
        let changed = near.filter_map(|id| {
            let (px, py) = corner(self, id);
            let old = self.terrain.patch(id).visual;
            let mut new = old;
            for (v, row) in new.iter_mut().enumerate() {
                for (u, visual) in row.iter_mut().enumerate() {
                    let (dx, dy) = (u as f64 + px - x, v as f64 + py - y);
                    let near = dx * dx + dy * dy < radius * radius;
                    let inside = match brush.shape {
                        Shape::Gaussian => near,
                        Shape::Square => dx.abs() < radius && dy.abs() < radius,
                        Shape::Noise => near && random.draw() & 255 > 128,
                    };
                    if !inside {
                        continue;
                    }
                    let middle = |cell: usize| (cell as f64 + 0.5) / VISUAL_CELLS as f64;
                    let height = || self.terrain.height_at(id, middle(u), middle(v));
                    let allowed = match limit {
                        None => true,
                        Some(Limit::From(z)) => height() >= z,
                        Some(Limit::Below(z)) => height() < z,
                    };
                    if allowed {
                        *visual = paint.apply(*visual);
                    }
                }
            }
            (new != old).then_some((id, new))
        });
        changed.collect()
    }

    /// Add the missing patches in a circle around patch (x, y), or delete those that are there.
    pub fn edit_patches(&mut self, [x, y]: [i32; 2], radius: f32, add_at: Option<u16>) {
        let reach = radius.ceil() as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if ((dx * dx + dy * dy) as f32).sqrt() > radius {
                    continue;
                }
                match (add_at, self.terrain.get(x + dx, y + dy)) {
                    (Some(z), None) => {
                        self.add_patch(x + dx, y + dy, z);
                    }
                    (None, Some(id)) => self.delete_patch(id),
                    _ => {}
                }
            }
        }
    }
}

/// Where a patch begins in the world.
fn corner(document: &Document, id: PatchId) -> (f64, f64) {
    let patch = document.terrain.patch(id);
    let size = VISUAL_CELLS as f64;
    (f64::from(patch.x) * size, f64::from(patch.y) * size)
}

fn raised(height: i32, by: i32, limit: Option<i32>) -> u16 {
    let new = match limit {
        Some(limit) if by > 0 => (height + by).min(limit).max(height),
        Some(limit) if by < 0 => (height + by).max(limit).min(height),
        _ => height + by,
    };
    new.clamp(0, 0xffff) as u16
}

fn mean(values: impl Iterator<Item = (Option<u16>, f64)>) -> Option<u16> {
    let (mut sum, mut total) = (0.0, 0.0);
    for (value, weight) in values {
        if let Some(value) = value {
            sum += f64::from(value) * weight;
            total += weight;
        }
    }
    (total > 0.0).then(|| (sum / total).round() as u16)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StrokeKind {
    Sculpt,
    Paint(Paint),
    AddPatches,
    DeletePatches,
}

/// The settings that a stroke looks at while it goes on; they may change on the way.
#[derive(Debug, Clone, Copy)]
pub struct StrokeSettings {
    pub brush: Brush,
    /// Smooth instead of raising.
    pub smooth: bool,
    pub paint_limit: Option<Limit>,
    /// Height of new patches.
    pub height: u16,
    /// Radius in patches in which they are added or deleted.
    pub patch_radius: f32,
}

/// One drag of the mouse, a single step for undo.
#[derive(Debug, Clone, Copy)]
pub struct Stroke {
    kind: StrokeKind,
    at: [f64; 2],
    /// Way since the last stamp.
    since: f64,
}

impl Stroke {
    pub fn begin(
        kind: StrokeKind,
        at: [f64; 2],
        settings: &StrokeSettings,
        document: &mut Document,
        random: &mut FastRand,
    ) -> Self {
        document.open_group();
        let stroke = Self {
            kind,
            at,
            since: 0.0,
        };
        match kind {
            StrokeKind::AddPatches | StrokeKind::DeletePatches => {
                stroke.patches(at, settings, document);
            }
            _ => stroke.stamp(at, settings, document, random),
        }
        stroke
    }

    /// Where the mouse is on the terrain.
    pub fn at(&self) -> [f64; 2] {
        self.at
    }

    pub fn kind(&self) -> StrokeKind {
        self.kind
    }

    fn stamp(
        &self,
        at: [f64; 2],
        settings: &StrokeSettings,
        document: &mut Document,
        random: &mut FastRand,
    ) {
        match self.kind {
            StrokeKind::Paint(paint) => {
                document.paint(paint, &settings.brush, settings.paint_limit, at, random);
            }
            _ if settings.smooth => document.smooth(&settings.brush, at[0], at[1]),
            _ => document.sculpt(&settings.brush, at[0], at[1], random),
        }
    }

    fn patches(&self, at: [f64; 2], settings: &StrokeSettings, document: &mut Document) {
        let add = (self.kind == StrokeKind::AddPatches).then_some(settings.height);
        let patch = at.map(|v| (v / VISUAL_CELLS as f64).floor() as i32);
        document.edit_patches(patch, settings.patch_radius, add);
    }

    pub fn move_to(
        &mut self,
        to: [f64; 2],
        settings: &StrokeSettings,
        document: &mut Document,
        random: &mut FastRand,
    ) {
        let by = [to[0] - self.at[0], to[1] - self.at[1]];
        let way = (by[0] * by[0] + by[1] * by[1]).sqrt();
        let step = f64::from(settings.brush.radius) * SPACING;
        match self.kind {
            StrokeKind::AddPatches | StrokeKind::DeletePatches => {
                self.patches(to, settings, document);
            }
            StrokeKind::Sculpt => {
                let end = self.since + way;
                let mut stamps = 0;
                loop {
                    let part = (f64::from(stamps + 1) * step - self.since) / (end - self.since);
                    if part >= 1.0 || part.is_nan() {
                        break;
                    }
                    let at = [self.at[0] + part * by[0], self.at[1] + part * by[1]];
                    self.stamp(at, settings, document, random);
                    stamps += 1;
                }
                self.since = end - f64::from(stamps) * step;
            }
            StrokeKind::Paint(_) => {
                self.since += way;
                if self.since >= step {
                    self.stamp(to, settings, document, random);
                    self.since = 0.0;
                }
            }
        }
        self.at = to;
    }

    /// Strength of the stamp that ends a stroke of sculpting.
    pub fn last_strength(&self, brush: &Brush) -> f32 {
        let part = self.since / (f64::from(brush.radius) * SPACING);
        (part * part) as f32 * brush.strength
    }

    pub fn finish(self, settings: &StrokeSettings, document: &mut Document, random: &mut FastRand) {
        if self.kind == StrokeKind::Sculpt {
            let mut settings = *settings;
            settings.brush.strength = self.last_strength(&settings.brush);
            self.stamp(self.at, &settings, document, random);
        }
        document.close_group();
    }
}
