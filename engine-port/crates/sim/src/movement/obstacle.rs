//! What is in the way of a swing or a bolt.

use super::{Area, Block, Soup, Surroundings};

/// How much of the straight way between two points is free, if something ends it: the terrain, a
/// mesh or a block, whatever stops a character too. `None` if nothing does. The points have raw
/// heights.
pub fn first_obstacle(
    map: &dyn Surroundings,
    blocks: impl Iterator<Item = Block>,
    from: [f32; 3],
    to: [f32; 3],
) -> Option<f32> {
    let way = [0, 1, 2].map(|i| to[i] - from[i]);
    // Meshes are looked for in a circle, which has to hold the ends of slanting ways too.
    let around = way[0].hypot(way[1]) * 0.5;
    let area = Area::around_path(from, [way[0], way[1]], around);
    let mut soup = Soup::new(1.0, 2.0, 0.0, from, way);
    map.collect(&area, &mut soup);
    for block in blocks {
        soup.add_block(&block, &area);
    }
    let hits = soup.triangles.iter();
    let hits = hits.filter_map(|triangle| crossing(&triangle.tri, from, way));
    hits.min_by(f32::total_cmp)
}

/// Where a way meets a triangle from either side, as a part of its length.
fn crossing([a, b, c]: &[[f32; 3]; 3], from: [f32; 3], way: [f32; 3]) -> Option<f32> {
    /// Ways must not slip through between two triangles.
    const TOLERANCE: f32 = 0.0001;
    let minus = |p: [f32; 3], q: [f32; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let cross = |p: [f32; 3], q: [f32; 3]| {
        [
            p[1] * q[2] - p[2] * q[1],
            p[2] * q[0] - p[0] * q[2],
            p[0] * q[1] - p[1] * q[0],
        ]
    };
    let (e1, e2, start) = (minus(*b, *a), minus(*c, *a), minus(from, *a));
    let (p, q) = (cross(way, e2), cross(start, e1));
    let volume = dot(e1, p);
    if volume.abs() < 1e-6 {
        return None;
    }
    let u = dot(start, p) / volume;
    let v = dot(way, q) / volume;
    let part = dot(e2, q) / volume;
    let is_inside = u >= -TOLERANCE && v >= -TOLERANCE && u + v <= 1.0 + TOLERANCE;
    (is_inside && (0.0..=1.0).contains(&part)).then_some(part)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Flat;
    use super::*;
    use crate::server::blocks;
    use crate::structures::structure;

    const WALL: &str = "yy_wall";
    const DOORWAY: &str = "yy_doorway";

    /// With one structure in the middle, on ground at height 100.
    fn way(slug: &str, turn: u8, from: [f32; 3], to: [f32; 3]) -> Option<f32> {
        let kind = structure(slug).expect(slug).block();
        let block = blocks::placed(kind, 1, [0.0, 0.0, 100.0], turn);
        first_obstacle(&Flat(100), std::iter::once(block), from, to)
    }

    #[test]
    fn walls_end_a_way_and_doorways_do_not() {
        let chest = |x: f32, y: f32| [x, y, 164.0];
        // From south to north, slanting, and exactly along the edge between two triangles.
        for (x, to) in [(0.0, 0.0), (-3.0, 3.0), (2.5, 2.5)] {
            let part = way(WALL, 0, chest(x, -5.0), chest(to, 5.0));
            assert!((part.expect("a wall") - 0.4).abs() < 0.001, "{part:?}");
        }
        assert_eq!(way(DOORWAY, 0, chest(0.0, -5.0), chest(0.0, 5.0)), None);
        assert!(way(DOORWAY, 0, chest(3.6, -5.0), chest(3.6, 5.0)).is_some());
        // Turned it stands along the way, beside which there is room.
        assert_eq!(way(WALL, 1, chest(2.0, -5.0), chest(2.0, 5.0)), None);
        assert!(way(WALL, 1, chest(0.0, -5.0), chest(0.0, 5.0)).is_some());
        // Too short, and above.
        assert_eq!(way(WALL, 0, chest(0.0, -5.0), chest(0.0, -1.5)), None);
        let above = |y: f32| [0.0, y, 230.0];
        assert_eq!(way(WALL, 0, above(-5.0), above(5.0)), None);
        assert_eq!(
            way("tall_yy_block", 0, chest(0.0, -9.0), chest(0.0, 9.0)),
            None
        );
        // At the far end of a slanting way.
        assert!(way("yy_pillar", 0, chest(-9.0, -9.0), chest(0.5, 0.5)).is_some());
        // Into the ground.
        assert!(way(WALL, 0, [20.0, 0.0, 164.0], [20.0, 5.0, 90.0]).is_some());
    }
}
