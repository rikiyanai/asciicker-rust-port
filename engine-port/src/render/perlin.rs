//! The Perlin noise the C++ engine moves water and wind with.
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

fn permute(i: i32) -> i32 {
    PERMUTATION[(i & 255) as usize] as i32
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

fn grad(hash: i32, x: f64, y: f64, z: f64) -> f64 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = match h {
        0..4 => y,
        12 | 14 => x,
        _ => z,
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

pub fn noise(point: [f64; 3]) -> f64 {
    let [xi, yi, zi] = point.map(|v| v.floor() as i32 & 255);
    let [x, y, z] = point.map(|v| v - v.floor());
    // Value at one corner of the unit cube around the point.
    let corner = |dx: i32, dy: i32, dz: i32| {
        // Only the final lookups may run past 255, where the C++ table repeats.
        let hash = permute(permute(permute(xi + dx) + yi + dy) + zi + dz);
        grad(hash, x - dx as f64, y - dy as f64, z - dz as f64)
    };
    let edge = |dy, dz| lerp(fade(x), corner(0, dy, dz), corner(1, dy, dz));
    let face = |dz| lerp(fade(y), edge(0, dz), edge(1, dz));
    lerp(fade(z), face(0), face(1))
}

/// Four octaves of noise, mostly within `[0, 1]`. C++ `octaveNoise0_1(x, y, z, 4)`.
pub fn octave_noise(mut point: [f64; 3]) -> f64 {
    let (mut sum, mut amplitude) = (0.0, 1.0);
    for _ in 0..4 {
        sum += noise(point) * amplitude;
        point = point.map(|v| v * 2.0);
        amplitude *= 0.5;
    }
    sum * 0.5 + 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_values_computed_by_the_cpp_library() {
        let cases = [
            ([0.0, 0.0, 0.0], 0.5),
            ([1.35, -2.75, 0.02], 0.36619970764220211),
            ([-17.4, 33.1, 5.5], 0.44410309376000007),
            ([250.9, -0.05, 12.34], 0.29013053725780796),
        ];
        for (point, expected) in cases {
            assert!((octave_noise(point) - expected).abs() < 1e-12, "{point:?}");
        }
    }

    #[test]
    fn table_is_a_permutation() {
        let mut sorted = PERMUTATION;
        sorted.sort_unstable();
        assert!(sorted.iter().enumerate().all(|(i, &v)| i == v as usize));
    }
}
