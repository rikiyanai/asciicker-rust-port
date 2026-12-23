//! What the ground is made of, as far as footsteps are concerned.

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::physics::geometry::{Area, collect_terrain_triangles, collect_world_triangles};
use crate::physics::soup::Soup;
use crate::physics::step::Surroundings;

/// How far above its feet an actor may already stand on something, in raw heights.
const STEP_TOLERANCE: f32 = HEIGHT_SCALE as f32;

/// In the order of the slices of `footsteps.ogg`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Surface {
    Rock,
    Wood,
    Dirt,
    #[default]
    Grass,
    Bush,
    Blood,
    Water,
}

impl Surface {
    pub const ALL: [Surface; 7] = [
        Surface::Rock,
        Surface::Wood,
        Surface::Dirt,
        Surface::Grass,
        Surface::Bush,
        Surface::Blood,
        Surface::Water,
    ];

    /// The surface of a visual cell of the terrain.
    pub fn of_terrain(cell: u16) -> Self {
        let is_raised = cell >> 15 != 0;
        match cell & 0x3F {
            4 => Surface::Rock,
            5 => Surface::Blood,
            2 => Surface::Dirt,
            _ if is_raised => Surface::Bush,
            _ => Surface::Grass,
        }
    }

    /// The surface of a mesh face, guessed from the colours of its corners: grey is
    /// rock, green is grass and all others are wood.
    pub fn of_face(corners: [[u8; 3]; 3]) -> Self {
        let [r, g, b] = [0, 1, 2].map(|i| corners.iter().map(|color| color[i] as i32).sum::<i32>());
        let (surface, brightness, saturation) = if g >= b && g >= r {
            (Surface::Grass, g, (r - b).abs())
        } else if r >= b {
            (Surface::Wood, r, (g - b).abs())
        } else {
            (Surface::Wood, b, (r - g).abs())
        };
        if saturation * 10 < brightness {
            Surface::Rock
        } else {
            surface
        }
    }
}

/// What somebody stands on. Heights are raw. `None` where there is nothing below.
pub fn surface_below(
    surroundings: &Surroundings,
    [x, y, z]: [f32; 3],
    height: f32,
    water: f32,
) -> Option<Surface> {
    if (water - z) / height > 0.1 {
        return Some(Surface::Water);
    }
    let mut soup = Soup::new(1.0, 1.0, water);
    let area = Area::around_path([x, y], [0.0; 2], 0.1);
    collect_world_triangles(surroundings.world, surroundings.meshes, &area, &mut soup);
    collect_terrain_triangles(surroundings.terrain, &area, &mut soup);
    let heights = soup.items.iter().filter_map(|item| {
        let ground = height_at(&item.tri, x, y)?;
        (ground <= z + STEP_TOLERANCE).then_some((ground, item.surface))
    });
    heights
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, surface)| surface)
}

/// Height of a triangle at a position, if it covers it.
fn height_at([a, b, c]: &[[f32; 3]; 3], x: f32, y: f32) -> Option<f32> {
    let edge = |p: &[f32; 3], q: &[f32; 3]| (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0]);
    let weights = [edge(b, c), edge(c, a), edge(a, b)];
    let area: f32 = weights.iter().sum();
    let is_inside = weights.iter().all(|&weight| weight * area >= 0.0);
    (is_inside && area != 0.0)
        .then(|| (weights[0] * a[2] + weights[1] * b[2] + weights[2] * c[2]) / area)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_cells_have_the_surface_of_their_material() {
        assert_eq!(Surface::of_terrain(4), Surface::Rock);
        assert_eq!(Surface::of_terrain(2 | 0x8000), Surface::Dirt);
        assert_eq!(Surface::of_terrain(5), Surface::Blood);
        assert_eq!(Surface::of_terrain(1), Surface::Grass);
        assert_eq!(Surface::of_terrain(1 | 0x8000), Surface::Bush);
        // Only six bits number the material.
        assert_eq!(Surface::of_terrain(4 | 0x40), Surface::Rock);
    }

    #[test]
    fn mesh_faces_sound_like_their_colour() {
        let face = |color| Surface::of_face([color; 3]);
        assert_eq!(face([100, 100, 100]), Surface::Rock);
        assert_eq!(face([120, 80, 40]), Surface::Wood);
        assert_eq!(face([40, 120, 60]), Surface::Grass);
        assert_eq!(face([20, 40, 120]), Surface::Wood);
        assert_eq!(face([0, 0, 0]), Surface::Grass);
    }

    #[test]
    fn height_is_only_known_within_the_triangle() {
        let tri = [[0.0, 0.0, 0.0], [4.0, 0.0, 8.0], [0.0, 4.0, 0.0]];
        assert_eq!(height_at(&tri, 1.0, 1.0), Some(2.0));
        assert_eq!(height_at(&tri, 3.0, 3.0), None);
        let turned = [tri[2], tri[1], tri[0]];
        assert_eq!(height_at(&turned, 1.0, 1.0), Some(2.0));
    }
}
