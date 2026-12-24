//! What is drawn over the map: the grid, the brush, frames and labels.

use asciicker_sim::a3d::{HEIGHT_CELLS, Instance, VISUAL_CELLS};

use crate::canvas::{Canvas, Cell};
use crate::materials::Rgb;
use crate::math::transform;
use crate::tools::{Circle, CircleKind, Hover, Square, SquareKind};
use crate::view;
use crate::workbench::Workbench;
use crate::world::Bbox;

const DOT: u32 = 250;
const CROSS: u32 = 197;
const SELECTED: Rgb = [255, 220, 60];
const HOVERED: Rgb = [255, 60, 50];
const LABEL: Rgb = [255, 240, 150];
const SHADOW: Rgb = [20, 20, 20];
const PIN: Rgb = [120, 255, 160];
/// Meshes with more faces show their box instead.
const MOST_FACES: usize = 4000;

/// Colors of the map around the tool under the mouse.
#[derive(Debug)]
pub struct Shading<'a> {
    hover: &'a Hover,
    grid: f32,
    /// Terrain below this height is tinted, half as much if it is only a proposal.
    height: f64,
    strength: f32,
}

/// A place on the terrain that a cell of the screen shows.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub at: [f64; 3],
    /// How far the ground goes on in the next cell to the right and in the next one above.
    pub next: [[f64; 2]; 2],
    /// How much higher or lower the neighbors are.
    pub rise: f64,
    pub elevated: bool,
}

impl Place {
    /// How much something changes from cell to cell, across the screen or upwards, whichever
    /// is more.
    fn step(&self, change: impl Fn([f64; 2]) -> f64) -> f64 {
        let [right, up] = self.next.map(|by| change(by).abs());
        right.max(up)
    }
}

/// Whether a line belongs to the cell whose middle is so far from it, of all cells in the
/// direction in which they are `step` apart. The middle between two cells goes to one of them,
/// also if it is not hit exactly.
fn is_on_line(from_line: f64, step: f64) -> bool {
    const BIAS: f64 = 1e-6;
    (-0.5..0.5).contains(&(from_line / step + BIAS))
}

type Color = [f32; 3];

fn mix(from: Color, to: Color, part: f32) -> Color {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
}

impl<'a> Shading<'a> {
    pub fn new(bench: &'a Workbench) -> Self {
        let editor = &bench.editor;
        let hover = &bench.hover;
        Self {
            hover,
            grid: editor.grid,
            height: hover.height.unwrap_or(editor.probe_height).into(),
            strength: if hover.height.is_some() { 0.5 } else { 1.0 },
        }
    }

    pub fn shade(&self, place: &Place, color: Rgb) -> Rgb {
        let mut color = color.map(|v| f32::from(v) / 255.0);
        if let Some(square) = &self.hover.square {
            color = mark(square, place.at, color);
        }
        let above = place.at[2] - self.height;
        if above < 0.0 {
            color = mix(color, [0.25, 0.5, 0.75], 0.1 + 0.1 * self.strength);
        }
        if self.height > 0.0 && above.abs() < place.rise.max(1.0) * 0.5 {
            color = color.map(|v| v * (1.0 - 0.5 * self.strength));
        }
        let line = self.line(place) * self.grid;
        let grid = if place.elevated {
            [0.0, 1.0, 1.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        color = mix(color, grid, line);
        if let Some(circle) = &self.hover.circle {
            color = self.brush(circle, place, color);
        }
        color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    /// How much of the grid is in the cell. Its lines vanish when they come too close.
    fn line(&self, place: &Place) -> f32 {
        let spacings = [
            1.0,
            (VISUAL_CELLS / HEIGHT_CELLS) as f64,
            VISUAL_CELLS as f64,
        ];
        let mut strongest: f32 = 0.0;
        for axis in 0..2 {
            let step = place.step(|by| by[axis]);
            for spacing in spacings {
                let density = step / spacing;
                let from_line =
                    (place.at[axis] + 0.5 * spacing).rem_euclid(spacing) - 0.5 * spacing;
                if density < 0.25 && is_on_line(from_line, step) {
                    let strength = (-(density * 4.0).log2()).clamp(0.0, 1.0);
                    strongest = strongest.max(0.6 * strength as f32);
                }
            }
        }
        strongest
    }

    fn brush(&self, circle: &Circle, place: &Place, color: Color) -> Color {
        let [x, y] = [0, 1].map(|i| place.at[i] - circle.at[i]);
        let away = x.hypot(y);
        let radius = f64::from(circle.radius);
        let on_edge = is_on_line(away - radius, place.step(|[u, v]| (u * x + v * y) / away));
        let inside = (1.0 - away / radius).max(0.0) as f32;
        let ([r, g, b], edge) = match circle.kind {
            CircleKind::Paint => (color, 0.5),
            CircleKind::Sculpt => {
                let rest = 1.0 - inside;
                ([color[0], color[1] * rest, color[2] * rest], 0.25)
            }
            CircleKind::Smooth => {
                let rest = 1.0 - inside;
                ([color[0] * rest, color[1] * rest, color[2]], 0.25)
            }
        };
        let light = if on_edge { 1.0 - edge } else { 1.0 };
        [r * light, g * light, b * light]
    }
}

fn mark(square: &Square, at: [f64; 3], color: Color) -> Color {
    let inside = (0..2).all(|i| {
        let from = square.from[i];
        (from..from + square.size).contains(&at[i])
    });
    let mark = match square.kind {
        _ if !inside => return color,
        SquareKind::Diagonal => [0.0, 1.0, 0.0],
        SquareKind::Cell => [0.0, 0.0, 1.0],
        SquareKind::DeletedPatch => [1.0, 0.2, 0.0],
    };
    mix(color, mark, 0.25)
}

impl Workbench {
    /// Frames and labels over the map.
    pub fn overlay(&self) -> Canvas {
        let input = &self.ui.input;
        let mut canvas = Canvas::new(input.size);
        let world = &self.editor.document.world;
        for &id in &self.editor.selection {
            self.draw_box(&mut canvas, world.bbox(id), SELECTED);
        }
        if let Some(id) = self.hover.target.filter(|&id| world.contains(id)) {
            self.draw_hovered(&mut canvas, world.get(id), world.bbox(id));
        }
        if let Some([x, y]) = self.hover.new_patch {
            let size = VISUAL_CELLS as f64;
            let z = f64::from(self.editor.probe_height);
            let corners = [[0, 0], [1, 0], [1, 1], [0, 1]]
                .map(|[u, v]| [f64::from(x + u) * size, f64::from(y + v) * size, z]);
            for i in 0..4 {
                let line = [corners[i], corners[(i + 1) % 4]];
                self.draw_line(&mut canvas, line, DOT, [255; 3]);
            }
        }
        if let Some(area) = self.hover.area {
            self.draw_area(&mut canvas, area);
        }
        if self.tools.markers {
            let document = &self.editor.document;
            for marker in &document.markers {
                if let Some(label) = view::marker_label(marker) {
                    let at = view::marker_position(document, marker);
                    self.draw_label(&mut canvas, at, &label, LABEL);
                }
            }
        }
        for pin in &self.editor.pins {
            let at = pin.pos.map(f64::from);
            self.draw_label(&mut canvas, at, &format!("#{}", pin.id), PIN);
        }
        canvas
    }

    /// Where a point of the world is in cells.
    fn cell_of(&self, at: [f64; 3]) -> Option<[f32; 2]> {
        let input = &self.ui.input;
        let [x, y] = self.editor.view.project(input.pixels(), at)?;
        Some([x / input.cell[0] as f32, y / input.cell[1] as f32])
    }

    fn draw_label(&self, canvas: &mut Canvas, at: [f64; 3], label: &str, color: Rgb) {
        if let Some([x, y]) = self.cell_of(at) {
            let x = x as i32 - label.chars().count() as i32 / 2;
            canvas.text(x, y as i32, label, color, Some(SHADOW));
        }
    }

    fn draw_line(&self, canvas: &mut Canvas, [from, to]: [[f64; 3]; 2], glyph: u32, fg: Rgb) {
        if let (Some(from), Some(to)) = (self.cell_of(from), self.cell_of(to)) {
            canvas.line(from, to, glyph, fg);
        }
    }

    fn draw_box(&self, canvas: &mut Canvas, bbox: Bbox, color: Rgb) {
        let bbox = bbox.map(f64::from);
        let corner = |bits: usize| [0, 1, 2].map(|axis| bbox[2 * axis + (bits >> axis & 1)]);
        for from in 0..8 {
            for axis in 0..3 {
                let to = from | 1 << axis;
                if to != from {
                    self.draw_line(canvas, [corner(from), corner(to)], DOT, color);
                }
            }
        }
    }

    /// The edges of a mesh, or a box around other things.
    fn draw_hovered(&self, canvas: &mut Canvas, data: &Instance, bbox: Bbox) {
        let library = &self.editor.document.library;
        if let Instance::Mesh { mesh_id, tm, .. } = data
            && let Some(mesh) = library.mesh(mesh_id)
            && mesh.faces.len() <= MOST_FACES
        {
            for corners in mesh.triangles(false) {
                let corners = corners.map(|vertex| transform(tm, vertex.pos));
                for i in 0..3 {
                    let line = [corners[i], corners[(i + 1) % 3]];
                    self.draw_line(canvas, line, DOT, HOVERED);
                }
            }
        } else {
            self.draw_box(canvas, bbox, HOVERED);
        }
    }

    fn draw_area(&self, canvas: &mut Canvas, [from, to]: [[f32; 2]; 2]) {
        let [w, h] = self.ui.input.cell;
        let cell = |[x, y]: [f32; 2]| [x / w as f32, y / h as f32];
        let ([x0, y0], [x1, y1]) = (cell(from), cell(to));
        for [from, to] in [
            [[x0, y0], [x1, y0]],
            [[x0, y1], [x1, y1]],
            [[x0, y0], [x0, y1]],
            [[x1, y0], [x1, y1]],
        ] {
            canvas.line(from, to, DOT, SELECTED);
        }
        for [x, y] in [[x0, y0], [x1, y0], [x0, y1], [x1, y1]] {
            let corner = Cell {
                glyph: CROSS,
                fg: SELECTED,
                bg: None,
            };
            canvas.put(x as i32, y as i32, corner);
        }
    }
}
