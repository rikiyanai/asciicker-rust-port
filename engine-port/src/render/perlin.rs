//! The Perlin noise the C++ engine animates water with.
//!
//! Port of the 3D case of `siv::PerlinNoise` (Copyright (C) 2013-2019 Ryo Suzuki,
//! MIT license). The C++ library shuffles its table with `std::shuffle` and the
//! default random engine; `PERMUTATION` is that result, so waves match exactly.

#[rustfmt::skip]
const PERMUTATION: [u8; 256] = [
    244, 63, 164, 66, 95, 33, 248, 214, 20, 35, 183, 197, 134, 73, 36, 19,
    30, 109, 195, 151, 162, 240, 59, 215, 119, 145, 209, 12, 78, 106, 221, 238,
    208, 135, 26, 139, 219, 232, 181, 108, 144, 251, 180, 98, 117, 255, 83, 87,
    62, 234, 68, 43, 233, 196, 142, 75, 182, 88, 204, 32, 47, 254, 122, 173,
    184, 86, 242, 125, 79, 93, 150, 163, 16, 31, 253, 69, 76, 100, 148, 192,
    25, 82, 247, 72, 94, 141, 6, 53, 157, 48, 4, 74, 237, 131, 202, 186,
    50, 27, 46, 80, 39, 8, 246, 193, 77, 45, 116, 200, 13, 218, 3, 191,
    171, 55, 166, 216, 137, 107, 37, 231, 210, 91, 158, 90, 224, 2, 174, 172,
    65, 136, 124, 211, 199, 160, 146, 0, 54, 189, 14, 149, 56, 1, 112, 228,
    126, 24, 168, 102, 21, 153, 140, 10, 67, 132, 118, 104, 155, 89, 11, 178,
    177, 190, 99, 167, 194, 105, 222, 7, 143, 236, 212, 111, 128, 249, 185, 71,
    176, 243, 250, 138, 245, 15, 121, 179, 187, 18, 52, 130, 113, 42, 207, 188,
    44, 114, 230, 223, 133, 22, 34, 129, 170, 203, 226, 201, 92, 101, 85, 51,
    61, 115, 64, 220, 97, 217, 154, 70, 96, 110, 120, 206, 60, 29, 175, 213,
    241, 17, 23, 161, 152, 103, 38, 156, 9, 41, 147, 235, 40, 252, 5, 58,
    229, 169, 127, 225, 81, 205, 165, 198, 123, 28, 49, 239, 57, 159, 84, 227,
];

/// Points that are computed side by side.
pub const LANES: usize = 4;

type Lanes = [f64; LANES];

#[inline(always)]
fn permute(i: i32) -> usize {
    PERMUTATION[(i & 255) as usize] as usize
}

#[inline(always)]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline(always)]
fn lerp(t: Lanes, a: Lanes, b: Lanes) -> Lanes {
    std::array::from_fn(|i| a[i] + t[i] * (b[i] - a[i]))
}

/// The direction for a hash below 16: factors of x, y and z, of which one is 0.
fn gradient(h: usize) -> [f64; 3] {
    let u = if h < 8 { 0 } else { 1 };
    let v = match h {
        0..4 => 1,
        12 | 14 => 0,
        _ => 2,
    };
    let mut factors = [0.0; 3];
    factors[u] = if h & 1 == 0 { 1.0 } else { -1.0 };
    factors[v] = if h & 2 == 0 { 1.0 } else { -1.0 };
    factors
}

/// The noise in a plane of constant z.
struct Slice {
    /// Position between the two layers of cube corners around the plane, smoothed.
    blend: f64,
    /// The gradients in both layers by the hash of x and y.
    hashes: [[u8; 2]; 256],
    /// For both layers and all gradients: the factors of x and y, and what z adds.
    gradients: [[[f64; 3]; 16]; 2],
}

impl Slice {
    fn new(z: f64) -> Self {
        let (layer, z) = (z.floor() as i32 & 255, z - z.floor());
        Self {
            blend: fade(z),
            hashes: std::array::from_fn(|hash| {
                [0, 1].map(|dz| permute(hash as i32 + layer + dz) as u8 & 15)
            }),
            gradients: [0.0, 1.0].map(|dz| {
                std::array::from_fn(|hash| {
                    let [x, y, along_z] = gradient(hash);
                    [x, y, along_z * (z - dz)]
                })
            }),
        }
    }

    #[inline(always)]
    fn noise(&self, x: Lanes, y: Lanes) -> Lanes {
        let cell = |v: Lanes| v.map(|v| v.floor() as i32 & 255);
        let (xi, yi) = (cell(x), cell(y));
        let fraction = |v: Lanes| v.map(|v| v - v.floor());
        let (x, y) = (fraction(x), fraction(y));
        // Values of both layers at one corner of the square around each point.
        let corner = |dx: i32, dy: i32| -> [Lanes; 2] {
            let found: [_; LANES] = std::array::from_fn(|i| {
                self.hashes[permute(permute(xi[i] + dx) as i32 + yi[i] + dy)]
            });
            [0, 1].map(|layer| {
                let gradients =
                    found.map(|hashes| self.gradients[layer][hashes[layer] as usize & 15]);
                let [gx, gy, gz]: [Lanes; 3] =
                    std::array::from_fn(|axis| std::array::from_fn(|i| gradients[i][axis]));
                std::array::from_fn(|i| {
                    gx[i] * (x[i] - dx as f64) + gy[i] * (y[i] - dy as f64) + gz[i]
                })
            })
        };
        let corners = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
        let (fade_x, fade_y) = (x.map(fade), y.map(fade));
        let layer = |z: usize| {
            let edge = |i: usize| lerp(fade_x, corners[i][z], corners[i + 1][z]);
            lerp(fade_y, edge(0), edge(2))
        };
        lerp([self.blend; LANES], layer(0), layer(1))
    }
}

const OCTAVES: usize = 4;

/// Four octaves of noise in a plane of constant z. C++ `octaveNoise0_1(x, y, z, 4)`.
pub struct OctaveNoise([Slice; OCTAVES]);

impl OctaveNoise {
    pub fn new(z: f64) -> Self {
        Self(std::array::from_fn(|octave| {
            Slice::new(z * (1 << octave) as f64)
        }))
    }

    /// Values at some points, mostly within `[0, 1]`.
    #[inline(always)]
    pub fn at(&self, mut x: Lanes, mut y: Lanes) -> Lanes {
        let (mut sum, mut amplitude) = ([0.0; LANES], 1.0);
        for slice in &self.0 {
            let noise = slice.noise(x, y);
            sum = std::array::from_fn(|i| sum[i] + noise[i] * amplitude);
            (x, y) = (x.map(|v| v * 2.0), y.map(|v| v * 2.0));
            amplitude *= 0.5;
        }
        sum.map(|sum| sum * 0.5 + 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_values_computed_by_the_cpp_library() {
        let cases = [
            ([0.0, 0.0, 0.0], 0.5),
            ([1.35, -2.75, 0.02], 0.366_199_707_642_202_1),
            ([-17.4, 33.1, 5.5], 0.44410309376000007),
            ([250.9, -0.05, 12.34], 0.29013053725780796),
        ];
        for (point, expected) in cases {
            let [x, y, z] = point;
            let noise = OctaveNoise::new(z).at([x, 0.5, x, 0.5], [y, 0.5, y, 0.5]);
            assert!((noise[0] - expected).abs() < 1e-12, "{point:?}");
            assert_eq!(noise[0], noise[2]);
        }
    }

    #[test]
    fn table_is_a_permutation() {
        let mut sorted = PERMUTATION;
        sorted.sort_unstable();
        assert!(sorted.iter().enumerate().all(|(i, &v)| i == v as usize));
    }
}
