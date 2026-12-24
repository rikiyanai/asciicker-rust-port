//! Angles that loops can compute for several points at once.
//!
//! They are not rounded like those of the standard library, so results that have to be the same
//! are only taken where [`rounded`] is certain.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// More than the results differ from those of the standard library, in radians.
pub const ERROR: f64 = 1e-11;

/// Arc tangent of a value from 0 to 1. The approximation is the one of the Cephes library.
#[inline(always)]
fn atan(t: f64) -> f64 {
    let is_large = t > 0.66;
    let reduced = (t - 1.0) / (t + 1.0);
    let x = if is_large { reduced } else { t };
    let z = x * x;
    let p = -8.750_608_600_031_904e-1;
    let p = p * z - 1.615_753_718_733_365e1;
    let p = p * z - 7.500_855_792_314_705e1;
    let p = p * z - 1.228_866_684_490_136_2e2;
    let p = p * z - 6.485_021_904_942_025e1;
    let q = z + 2.485_846_490_142_306_3e1;
    let q = q * z + 1.650_270_098_316_988_5e2;
    let q = q * z + 4.328_810_604_912_902_7e2;
    let q = q * z + 4.853_903_996_359_137e2;
    let q = q * z + 1.945_506_571_482_614e2;
    let angle = x + x * (z * p / q);
    if is_large { angle + FRAC_PI_4 } else { angle }
}

/// Like `y.atan2(x)`, but not for the origin.
#[inline(always)]
pub fn atan2(y: f64, x: f64) -> f64 {
    let (up, across) = (y.abs(), x.abs());
    let is_steep = up > across;
    let small = if is_steep { across } else { up };
    let large = if is_steep { up } else { across };
    let angle = atan(small / large);
    let angle = if is_steep { FRAC_PI_2 - angle } else { angle };
    let angle = if x < 0.0 { PI - angle } else { angle };
    if y < 0.0 { -angle } else { angle }
}

/// Like `x.acos()`.
#[inline(always)]
pub fn acos(x: f64) -> f64 {
    2.0 * atan2((1.0 - x).sqrt(), (1.0 + x).sqrt())
}

/// `value` as `f32`, and whether everything that differs less than `error` from it is rounded
/// to the same.
#[inline(always)]
pub fn rounded(value: f64, error: f64) -> (f32, bool) {
    let low = (value - error) as f32;
    (low, low == (value + error) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_are_close_to_those_of_the_standard_library() {
        for i in -100_000..=100_000 {
            // Densest at the ends, where the arc cosine is steepest.
            let x = (i as f64 / 100_000.0 * FRAC_PI_2).sin();
            assert!((acos(x) - x.acos()).abs() < 0.1 * ERROR, "acos {x}");
            let turn = i as f64 / 100_000.0 * PI;
            let (y, x) = (3.0 * turn.sin(), 3.0 * turn.cos());
            assert!((atan2(y, x) - y.atan2(x)).abs() < 0.1 * ERROR, "{y} {x}");
        }
    }

    #[test]
    fn rounding_is_only_certain_away_from_the_middle_between_two_values() {
        let next = f32::from_bits(1.0f32.to_bits() + 1);
        let middle = 0.5 * (1.0 + next as f64);
        assert!(!rounded(middle, 1e-12).1);
        assert_eq!(rounded(middle - 1e-10, 1e-12), (1.0, true));
        assert_eq!(rounded(middle + 1e-10, 1e-12), (next, true));
    }
}
