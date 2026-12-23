//! The triangles around a character.

use super::geometry::compute_plane;

/// A triangle a character can collide with.
#[derive(Debug, Clone)]
pub struct SoupItem {
    pub tri: [[f32; 3]; 3],
    /// Material index of the terrain, 0 for meshes.
    pub material: i32,
    /// Plane equation: `dot(nrm, p) + w = 0`.
    pub nrm: [f32; 4],
}

/// Triangles scaled so that a character is a sphere with radius 1.
#[derive(Debug)]
pub struct Soup {
    pub items: Vec<SoupItem>,
    pub mul_xy: f32,
    pub mul_z: f32,
    /// Raw height of the highest triangle.
    pub max_height: f32,
}

impl Soup {
    pub fn new(mul_xy: f32, mul_z: f32, max_height: f32) -> Self {
        Self {
            items: Vec::new(),
            mul_xy,
            mul_z,
            max_height,
        }
    }

    /// Add a triangle that is already scaled.
    pub fn push(&mut self, tri: [[f32; 3]; 3], material: i32) {
        self.items.push(SoupItem {
            tri,
            material,
            nrm: compute_plane(&tri[0], &tri[1], &tri[2]),
        });
    }
}
