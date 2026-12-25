//! What is below a place of the map, for those who do not walk there.

use super::Surroundings;
use super::soup::{Area, Soup};
use super::step::MAX_STEP_UP;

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

/// Raw height at which a body of `height` can stand at `[x, y]`: on the terrain, or on the
/// first surface above it that leaves enough room. `None` beside the map. C++ lets players start
/// a little above raised cells, which do not carry them, and inside of meshes.
pub fn standing_height(map: &dyn Surroundings, [x, y]: [f32; 2], height: f32) -> Option<f32> {
    let terrain = map.ground_below(x.into(), y.into())?;
    let pos = [x, y, terrain];
    let mut soup = Soup::new(1.0, 2.0, terrain, pos, [0.0; 3]);
    map.collect(&Area::around_path(pos, [0.0; 2], 0.0), &mut soup);
    let surfaces = soup.triangles.iter();
    let mut surfaces: Vec<f32> = surfaces.filter_map(|t| t.height_at(x, y)).collect();
    surfaces.sort_unstable_by(f32::total_cmp);
    let mut ground = terrain;
    for surface in surfaces {
        if surface > ground + height {
            break;
        }
        ground = ground.max(surface);
    }
    Some(ground)
}

/// Raw height at which an item lies that a map has at `pos`: on the `terrain`, as in C++, or on
/// the floor of a building where the map puts it, if people can step onto that. Otherwise the floor
/// would hide it.
pub fn item_height(map: &dyn Surroundings, pos: [f32; 3], terrain: f32) -> f32 {
    /// How far the floor may be from the place on the map: 0.35 units.
    const TOLERANCE: f32 = 5.6;
    let [x, y, z] = pos;
    if z <= terrain || z > terrain + MAX_STEP_UP || map.has_faults_of_cpp() {
        return terrain;
    }
    let mut soup = Soup::new(1.0, 2.0, terrain, pos, [0.0; 3]);
    map.collect(&Area::around_path(pos, [0.0; 2], 0.0), &mut soup);
    let surfaces = soup.triangles.iter().filter_map(|t| t.height_at(x, y));
    surfaces
        .filter(|surface| (surface - z).abs() <= TOLERANCE)
        .fold(terrain, f32::max)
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

        fn ground_below(&self, x: f64, _: f64) -> Option<f32> {
            (x < 9.0).then_some(-20.0)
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

    #[test]
    fn items_lie_on_low_floors() {
        let height = |z, terrain| item_height(&Bridge, [0.0, 0.0, z], terrain);
        assert_eq!(height(98.0, 80.0), 100.0, "on the bridge");
        assert_eq!(height(80.0, 80.0), 80.0, "on the terrain");
        assert_eq!(height(90.0, 80.0), 80.0, "far from the bridge");
        assert_eq!(height(100.0, 70.0), 70.0, "the bridge is out of reach");
    }

    #[test]
    fn bodies_stand_where_they_have_room() {
        let height = |at, height| standing_height(&Bridge, at, height);
        assert_eq!(height([0.0, 0.0], 15.0), Some(-20.0), "below the grass");
        assert_eq!(height([0.0, 0.0], 80.0), Some(0.0), "below the bridge");
        assert_eq!(height([0.0, 0.0], 110.0), Some(100.0), "on the bridge");
        assert_eq!(height([-50.0, 0.0], 110.0), Some(-20.0), "beside it");
        assert_eq!(height([50.0, 0.0], 80.0), None, "beside the map");
    }
}
