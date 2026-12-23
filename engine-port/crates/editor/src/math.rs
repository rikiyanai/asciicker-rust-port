//! The parts of `matrix.h` and `fast_rand.h` that the editor uses. Matrices are column-major.

use std::sync::atomic::{AtomicU64, Ordering};

/// A number that nothing had before, for what others have to draw again when it changes.
pub fn next_revision() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

pub type Matrix = [f64; 16];

/// World units of height in one unit of the ground plane.
pub const HEIGHT_SCALE: i32 = 16;

pub const IDENTITY: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| {
        let (row, col) = (i % 4, i / 4 * 4);
        a[row] * b[col]
            + a[row + 4] * b[col + 1]
            + a[row + 8] * b[col + 2]
            + a[row + 12] * b[col + 3]
    })
}

pub fn transform(m: &Matrix, v: [f32; 3]) -> [f64; 3] {
    let [x, y, z] = v.map(f64::from);
    std::array::from_fn(|i| m[i] * x + m[i + 4] * y + m[i + 8] * z + m[i + 12])
}

pub fn rotation(axis: [f64; 3], angle: f64) -> Matrix {
    let [x, y, z] = axis;
    let (c, s) = (angle.cos(), angle.sin());
    let d = 1.0 - c;
    [
        x * x * d + c,
        y * x * d + z * s,
        z * x * d - y * s,
        0.0,
        x * y * d - z * s,
        y * y * d + c,
        z * y * d + x * s,
        0.0,
        x * z * d + y * s,
        y * z * d - x * s,
        z * z * d + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn inverse(m: &Matrix) -> Option<Matrix> {
    let mut a = [[0.0; 8]; 4];
    for (row, values) in a.iter_mut().enumerate() {
        for col in 0..4 {
            values[col] = m[col * 4 + row];
        }
        values[4 + row] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col] == 0.0 {
            return None;
        }
        a.swap(col, pivot);
        let scale = a[col][col];
        a[col].iter_mut().for_each(|value| *value /= scale);
        let source = a[col];
        for (row, values) in a.iter_mut().enumerate() {
            if row != col {
                let factor = values[col];
                for (value, from) in values.iter_mut().zip(source) {
                    *value -= factor * from;
                }
            }
        }
    }
    Some(std::array::from_fn(|i| a[i % 4][4 + i / 4]))
}

/// A ray and the nearest thing it has hit so far.
#[derive(Debug, Clone)]
pub struct Ray {
    pub origin: [f64; 3],
    pub dir: [f64; 3],
    /// Where on the ray the nearest hit is.
    pub reach: f64,
    /// Leave out hits behind the origin.
    pub positive_only: bool,
    pub hit: [f64; 3],
    /// Not normalized. Sprites and items do not set it.
    pub normal: [f64; 3],
    pub color: [u8; 3],
}

impl Ray {
    pub fn new(origin: [f64; 3], dir: [f64; 3]) -> Self {
        Self {
            origin,
            dir,
            reach: f32::MAX.into(),
            positive_only: false,
            hit: [0.0; 3],
            normal: [0.0; 3],
            color: [255; 3],
        }
    }

    pub fn at(&self, t: f64) -> [f64; 3] {
        std::array::from_fn(|i| self.origin[i] + self.dir[i] * t)
    }

    /// The barycentric coordinates of the hit if the triangle is nearer than the last one.
    pub fn triangle(&mut self, [v0, v1, v2]: [[f64; 3]; 3]) -> Option<[f64; 2]> {
        const EPSILON: f64 = 0.0000001;
        let (edge1, edge2) = (sub(v1, v0), sub(v2, v0));
        let h = cross(self.dir, edge2);
        let a = dot(edge1, h);
        if a > -EPSILON && a < EPSILON {
            return None;
        }
        let f = 1.0 / a;
        let s = sub(self.origin, v0);
        let u = f * dot(s, h);
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = cross(s, edge1);
        let v = f * dot(self.dir, q);
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = f * dot(edge2, q);
        if self.positive_only && t < 0.0 || t > self.reach {
            return None;
        }
        self.reach = t;
        self.hit = self.at(t);
        self.normal = cross(edge1, edge2);
        Some([u, v])
    }

    /// Whether the line of the ray passes through the box, with some tolerance.
    pub fn meets_box(&self, bbox: [f64; 6]) -> bool {
        self.box_range(bbox, 1e-3).is_some()
    }

    /// The part of the line in the box, grown by `margin`.
    pub fn box_range(&self, bbox: [f64; 6], margin: f64) -> Option<[f64; 2]> {
        let mut range = [f64::MIN, f64::MAX];
        for axis in 0..3 {
            let (low, high) = (bbox[axis * 2] - margin, bbox[axis * 2 + 1] + margin);
            let (dir, origin) = (self.dir[axis], self.origin[axis]);
            if dir.abs() < 1e-9 {
                if origin < low || origin > high {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - origin) / dir, (high - origin) / dir);
            range = [range[0].max(a.min(b)), range[1].min(a.max(b))];
            if range[0] > range[1] {
                return None;
            }
        }
        Some(range)
    }
}

/// The random numbers of the C++ editor, from 0 to 32767.
#[derive(Debug, Clone)]
pub struct FastRand(u32);

impl FastRand {
    pub fn new(seed: i32) -> Self {
        Self(seed as u32)
    }

    pub const MAX: i32 = 0x7fff;

    pub fn draw(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(214013).wrapping_add(2531011);
        (self.0 >> 16) as i32 & Self::MAX
    }
}

impl Default for FastRand {
    fn default() -> Self {
        Self(0x57654321)
    }
}
