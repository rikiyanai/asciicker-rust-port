//! How one looks at the map in the editor: a parallel projection of the whole world, not the
//! camera of the game.

use asciicker_sim::a3d::{HEIGHT_CELLS, MinimapMarker, VISUAL_CELLS};

use crate::document::Document;
use crate::math::{HEIGHT_SCALE, Matrix, Ray, inverse};

pub const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.25..=32.0;
/// How far above the ground the labels of markers are.
const LABEL_HEIGHT: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub pos: [f32; 3],
    /// In degrees.
    pub yaw: f32,
    /// In degrees, 90 is from above.
    pub pitch: f32,
    /// Pixels for one unit of the ground.
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            yaw: 45.0,
            pitch: 30.0,
            zoom: 10.0,
        }
    }
}

impl View {
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
    }

    pub fn set_pitch(&mut self, pitch: f32) {
        self.pitch = pitch.clamp(1.0, 90.0);
    }

    /// From the world to -1..1 on the screen.
    pub fn matrix(&self, size: [f32; 2]) -> Matrix {
        let [rx, ry] = size.map(|size| 0.5 * f64::from(size) / f64::from(self.zoom));
        let (sin, cos) = f64::from(self.yaw).to_radians().sin_cos();
        let (tilt, flat) = f64::from(self.pitch).to_radians().sin_cos();
        let [x, y, z] = self.pos.map(f64::from);
        let right = [cos / rx, sin / rx];
        let up = [
            -sin * tilt / ry,
            cos * tilt / ry,
            flat / f64::from(HEIGHT_SCALE) / ry,
        ];
        [
            right[0],
            up[0],
            0.0,
            0.0,
            right[1],
            up[1],
            0.0,
            0.0,
            0.0,
            up[2],
            2.0 / 65535.0,
            0.0,
            -(x * right[0] + y * right[1]),
            -(x * up[0] + y * up[1] + z * up[2]),
            -1.0,
            1.0,
        ]
    }

    /// The ray under a point of the screen. It starts a bit under the ground and goes down, so
    /// that nearer things are at lower places on it.
    pub fn ray(&self, size: [f32; 2], [x, y]: [f32; 2]) -> Option<Ray> {
        let inverse = inverse(&self.matrix(size))?;
        let x = 2.0 * f64::from(x) / f64::from(size[0]) - 1.0;
        let y = 1.0 - 2.0 * f64::from(y) / f64::from(size[1]);
        let at = |z: f64| -> [f64; 3] {
            let m = &inverse;
            std::array::from_fn(|i| m[i] * x + m[i + 4] * y + m[i + 8] * z + m[i + 12])
        };
        let (from, to) = (at(-1.1), at(-1.2));
        Some(Ray::new(from, std::array::from_fn(|i| to[i] - from[i])))
    }

    /// Where a point of the world is on the screen, unless it is far outside of it.
    pub fn project(&self, size: [f32; 2], [x, y, z]: [f64; 3]) -> Option<[f32; 2]> {
        let m = self.matrix(size);
        let [px, py] = [0, 1].map(|i| m[i] * x + m[i + 4] * y + m[i + 8] * z + m[i + 12]);
        let visible = px.abs() <= 1.2 && py.abs() <= 1.2;
        visible.then(|| {
            [
                ((px + 1.0) * 0.5 * f64::from(size[0])) as f32,
                ((1.0 - py) * 0.5 * f64::from(size[1])) as f32,
            ]
        })
    }

    /// How far a movement of the mouse goes on the ground.
    pub fn on_ground(&self, [dx, dy]: [f64; 2]) -> [f64; 2] {
        let (sin, cos) = f64::from(self.yaw).to_radians().sin_cos();
        let dy = -dy / f64::from(self.pitch).to_radians().sin();
        let zoom = f64::from(self.zoom);
        [(dx * cos - dy * sin) / zoom, (dx * sin + dy * cos) / zoom]
    }

    /// Look at the whole map, or at a part of it, from above.
    pub fn look_down(&mut self, [x0, y0, x1, y1]: [f32; 4], size: [f32; 2], document: &Document) {
        self.pos[0] = (x0 + x1) * 0.5;
        self.pos[1] = (y0 + y1) * 0.5;
        let patch = |v: f32| (f64::from(v) / VISUAL_CELLS as f64).floor() as i32;
        if let Some(height) = middle_height(document, patch(self.pos[0]), patch(self.pos[1])) {
            self.pos[2] = f32::from(height) + 200.0;
        }
        let span = (x1 - x0).max(y1 - y0);
        if span > 0.0 {
            self.set_zoom(size[0].min(size[1]) / span * 0.95);
        }
        self.pitch = 90.0;
        self.yaw = 0.0;
    }
}

/// Height in the middle of a patch.
pub fn middle_height(document: &Document, x: i32, y: i32) -> Option<u16> {
    let id = document.terrain.get(x, y)?;
    Some(document.terrain.patch(id).height[HEIGHT_CELLS / 2][HEIGHT_CELLS / 2])
}

/// The world that the terrain covers: `[x0, y0, x1, y1]`.
pub fn extent(document: &Document) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = document.terrain.bounds()?;
    Some([x0, y0, x1 + 1, y1 + 1].map(|v| (v * VISUAL_CELLS as i32) as f32))
}

/// What is written over a marker. Buildings that only have a number get nothing.
pub fn marker_label(marker: &MinimapMarker) -> Option<String> {
    if !marker.label.is_empty() {
        return Some(marker.label.clone());
    }
    let is_numbered = |name: &str| {
        let rest = name.strip_prefix("Building_").unwrap_or("");
        let end = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        end.len() < rest.len() && (end.is_empty() || end.starts_with("_clone"))
    };
    if marker.kind == 1 && is_numbered(&marker.name) {
        return None;
    }
    let words = marker.name.split(['_', '-', '.']);
    let label = words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!label.is_empty()).then_some(label)
}

/// Where the label of a marker is in the world.
pub fn marker_position(document: &Document, marker: &MinimapMarker) -> [f64; 3] {
    let [x, y] = marker.pos.map(f64::from);
    let height = document.smooth_height(x, y).unwrap_or(0.0);
    [x, y, height + LABEL_HEIGHT]
}
