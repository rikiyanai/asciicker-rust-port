//! A map for tests that do not need a real one.

use super::{Area, Soup, Surroundings, TerrainPatch};

/// Level ground without end at a raw height.
pub struct Flat(pub u16);

/// Ground without end that rises only along y: raw heights for the y of its corners, which are 2
/// world units apart.
pub struct Hill(pub fn(i32) -> u16);

impl Surroundings for Hill {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |i: usize| {
            let patch = |x: f64| (x / 8.0).floor() as i32;
            patch(area.center[i] - area.reach[i])..=patch(area.center[i] + area.reach[i])
        };
        for y in range(1) {
            for x in range(0) {
                let heights = std::array::from_fn(|row| [self.0(y * 8 + row as i32 * 2); 5]);
                soup.add_patch(&TerrainPatch {
                    corner: [x * 8, y * 8],
                    heights: &heights,
                    visual: &[[0; 8]; 8],
                    diag: 0,
                });
            }
        }
    }

    fn terrain_height(&self, x: f32, y: f32) -> Option<f32> {
        self.ground_below(x.into(), y.into())
    }

    fn ground_below(&self, _x: f64, y: f64) -> Option<f32> {
        let corner = (y / 2.0).floor();
        let [low, high] = [0, 2].map(|up| f64::from(self.0(corner as i32 * 2 + up)));
        Some((low + (high - low) * (y / 2.0 - corner)) as f32)
    }
}

impl Surroundings for Flat {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |i: usize| {
            let patch = |x: f64| (x / 8.0).floor() as i32;
            patch(area.center[i] - area.reach[i])..=patch(area.center[i] + area.reach[i])
        };
        for y in range(1) {
            for x in range(0) {
                soup.add_patch(&TerrainPatch {
                    corner: [x * 8, y * 8],
                    heights: &[[self.0; 5]; 5],
                    visual: &[[0; 8]; 8],
                    diag: 0,
                });
            }
        }
    }

    fn terrain_height(&self, _x: f32, _y: f32) -> Option<f32> {
        Some(self.0 as f32)
    }

    fn ground_below(&self, _x: f64, _y: f64) -> Option<f32> {
        Some(self.0 as f32)
    }
}
