//! What somebody stands on, for those who only hear it.

use super::Surroundings;
use super::soup::{Area, Soup};

/// How far above the feet the ground may be, in raw heights.
const TOLERANCE: f32 = 16.0;
/// The material of water, after those of the ground.
const WATER: i32 = 6;

/// The material below `pos` as in `MoveState::material`: that of the highest surface, or water
/// for a body of `height` that is in it with more than a tenth. `None` where nothing is below.
pub fn material_below(
    map: &dyn Surroundings,
    pos: [f32; 3],
    height: f32,
    water: f32,
) -> Option<i32> {
    let [x, y, z] = pos;
    if (water - z) / height > 0.1 {
        return Some(WATER);
    }
    let mut soup = Soup::new(1.0, 2.0, water, pos, [0.0; 3]);
    map.collect(&Area::around_path(pos, [0.0; 2], 0.0), &mut soup);
    let grounds = soup.triangles.iter().filter_map(|triangle| {
        let ground = triangle.height_at(x, y)?;
        (ground <= z + TOLERANCE).then_some((ground, triangle.material))
    });
    grounds
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, material)| material)
}

#[cfg(test)]
mod tests {
    use super::super::Face;
    use super::*;

    /// A wooden board at height 100 above grass at height 0.
    struct Bridge;

    impl Surroundings for Bridge {
        fn collect(&self, _: &Area, soup: &mut Soup) {
            let floor = |z, color| {
                let corners = [[-9.0, -9.0, z], [9.0, -9.0, z], [0.0, 9.0, z]];
                Face::new(corners, [color; 3]).expect("a solid face")
            };
            soup.add_faces(&[floor(100.0, [120, 80, 40, 0]), floor(0.0, [40, 120, 60, 0])]);
        }

        fn terrain_height(&self, _: f32, _: f32) -> Option<f32> {
            None
        }

        fn ground_below(&self, _: f64, _: f64) -> Option<f32> {
            None
        }
    }

    #[test]
    fn the_highest_surface_below_the_feet_counts() {
        let below = |z| material_below(&Bridge, [0.0, 0.0, z], 80.0, -50.0);
        assert_eq!(below(100.0), Some(1));
        assert_eq!(below(90.0), Some(1), "feet may be a little too low");
        assert_eq!(below(50.0), Some(3));
        assert_eq!(below(-40.0), None);
        assert_eq!(material_below(&Bridge, [0.0; 3], 80.0, 9.0), Some(WATER));
    }
}
