//! The triangles around a character. Port of C++ `MpSoupCollector`.

use super::{Block, Support, SupportSource, ski};

/// How far a surface may be from level to stand on: the cosine of its slope.
const MIN_SUPPORT_NORMAL: f32 = 0.25;
/// Boxes support characters whose center is up to this far beside them, in radii.
pub(super) const BOX_SUPPORT_MARGIN: f32 = 1.02;
/// Triangles support characters up to this part of their size beyond their edges.
const EDGE_TOLERANCE: f32 = 0.02;

/// A rectangle in world units, seen from above.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub center: [f64; 2],
    pub reach: [f64; 2],
}

impl Area {
    /// The surroundings of a character with `radius` that moves from `pos` by `motion`.
    pub(super) fn around_path(pos: [f32; 3], motion: [f32; 2], radius: f32) -> Self {
        Self {
            center: [0, 1].map(|i| pos[i] as f64 + motion[i] as f64 * 0.5),
            reach: motion.map(|m| m.abs() as f64 * 0.5 + radius as f64 + 0.1),
        }
    }

    /// Whether something with the given x and y bounds may be inside.
    pub fn touches(&self, min: [f32; 2], max: [f32; 2]) -> bool {
        // The four clipping planes of C++, calculated in the same order.
        (0..2).all(|i| {
            max[i] as f64 + (self.reach[i] - self.center[i]) > 0.0
                && -(min[i] as f64) + (self.reach[i] + self.center[i]) > 0.0
        })
    }

    /// Whether something with the given bounds is in the circle around the area, where C++
    /// looks for meshes.
    pub fn touches_circle(&self, min: [f32; 2], max: [f32; 2]) -> bool {
        let distance = [0, 1].map(|i| {
            let center = self.center[i] as f32 as f64;
            let nearest = if center < min[i] as f64 {
                min[i] as f64
            } else if center > max[i] as f64 {
                max[i] as f64
            } else {
                center
            };
            nearest - center
        });
        let reach = self.reach[0].max(self.reach[1]) as f32;
        (distance[0] * distance[0] + distance[1] * distance[1]).sqrt() <= reach as f64
    }
}

/// A patch of the terrain, as in the map file.
#[derive(Debug, Clone, Copy)]
pub struct TerrainPatch<'a> {
    /// The corner with the lowest coordinates in world units.
    pub corner: [i32; 2],
    pub heights: &'a [[u16; 5]; 5],
    pub visual: &'a [[u16; 8]; 8],
    pub diag: u16,
}

/// A triangle of a mesh in world coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub corners: [[f32; 3]; 3],
    pub material: i32,
}

impl Face {
    /// `None` for leaves, which do not block the way. `colors` are those of the corners.
    pub fn new(corners: [[f32; 3]; 3], colors: [[u8; 4]; 3]) -> Option<Self> {
        if colors.iter().any(|c| c[3] > 128) {
            return None;
        }
        let [r, g, b] = [0, 1, 2].map(|i| colors.iter().map(|c| c[i] as i32).sum::<i32>());
        let (material, light, saturation) = if g >= b && g >= r {
            (3, g, (r - b).abs())
        } else if r >= g && r >= b {
            (1, r, (g - b).abs())
        } else {
            (1, b, (r - g).abs())
        };
        let is_gray = saturation * 10 < light;
        Some(Self {
            corners,
            material: if is_gray { 0 } else { material },
        })
    }
}

/// Where a triangle comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Terrain,
    Mesh,
    Block(u16),
}

/// A triangle in space where a character is a sphere with radius 1.
#[derive(Debug, Clone)]
pub(super) struct Triangle {
    pub tri: [[f32; 3]; 3],
    /// Plane equation: `dot(plane, p) + plane[3] = 0`.
    pub plane: [f32; 4],
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub material: i32,
    pub origin: Origin,
}

impl Triangle {
    fn new(tri: [[f32; 3]; 3], [a, b, c]: [[f32; 3]; 3], material: i32, origin: Origin) -> Self {
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let [x, y, z] = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let scale = 1.0 / (x * x + y * y + z * z).sqrt();
        let [x, y, z] = [x * scale, y * scale, z * scale];
        Self {
            tri,
            plane: [x, y, z, -(a[0] * x + a[1] * y + a[2] * z)],
            min: [0, 1, 2].map(|i| tri[0][i].min(tri[1][i].min(tri[2][i]))),
            max: [0, 1, 2].map(|i| tri[0][i].max(tri[1][i].max(tri[2][i]))),
            material,
            origin,
        }
    }

    /// Whether the bounds block the way too, as those of all but the lowest faces of
    /// meshes do.
    pub fn is_box(&self) -> bool {
        let up = self.plane[2];
        self.origin != Origin::Terrain && (up > MIN_SUPPORT_NORMAL || up.abs() < 0.85)
    }

    fn support(&self, z: f32) -> Support {
        let (source, block) = match self.origin {
            Origin::Terrain => (SupportSource::Terrain, None),
            Origin::Mesh => (SupportSource::Mesh, None),
            Origin::Block(item_id) => (SupportSource::Block, Some(item_id)),
        };
        Support { source, z, block }
    }

    /// Height of the triangle at `[x, y]`, slightly beyond its edges too.
    pub fn height_at(&self, x: f32, y: f32) -> Option<f32> {
        let [a, b, c] = &self.tri;
        let v0 = [b[0] - a[0], b[1] - a[1]];
        let v1 = [c[0] - a[0], c[1] - a[1]];
        let v2 = [x - a[0], y - a[1]];
        let dot = |p: [f32; 2], q: [f32; 2]| p[0] * q[0] + p[1] * q[1];
        let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
        let (d20, d21) = (dot(v2, v0), dot(v2, v1));
        let area = d00 * d11 - d01 * d01;
        if area.abs() < 0.000_000_1 {
            return None;
        }
        let v = (d11 * d20 - d01 * d21) / area;
        let w = (d00 * d21 - d01 * d20) / area;
        let u = 1.0 - v - w;
        let is_inside = [u, v, w]
            .iter()
            .all(|k| (-EDGE_TOLERANCE..=1.0 + EDGE_TOLERANCE).contains(k));
        is_inside.then(|| u * a[2] + v * b[2] + w * c[2])
    }
}

/// Triangles around a character, scaled so that the character is a sphere with radius 1.
#[derive(Debug)]
pub struct Soup {
    pub(super) triangles: Vec<Triangle>,
    /// The lowest and the highest corners of the boxes of blocks, scaled like the triangles.
    boxes: Vec<[[f32; 3]; 2]>,
    pub(super) mul_xy: f32,
    pub(super) mul_z: f32,
    /// Raw height of the highest triangle.
    pub(super) max_height: f32,
    /// What the character can reach in world units. Triangles beyond do not matter.
    reach: [[f32; 2]; 2],
}

impl Soup {
    /// For a character at `pos` that moves by `motion`, sliding in any direction. Unlike
    /// `pos` the `motion` has three numbers in the same unit.
    pub(super) fn new(
        radius: f32,
        height: f32,
        water: f32,
        pos: [f32; 3],
        motion: [f32; 3],
    ) -> Self {
        let distance = motion.iter().map(|m| m * m).sum::<f32>().sqrt();
        let reach = distance + radius * (BOX_SUPPORT_MARGIN + 0.1);
        Self {
            triangles: Vec::new(),
            boxes: Vec::new(),
            mul_xy: 1.0 / radius,
            mul_z: 2.0 / height,
            max_height: water,
            reach: [0, 1].map(|i| [pos[i] - reach, pos[i] + reach]),
        }
    }

    /// Whether the character may touch something with the given corners in world units.
    fn is_near(&self, corners: &[[f32; 3]]) -> bool {
        self.reach.iter().enumerate().all(|(i, [low, high])| {
            let along = || corners.iter().map(|corner| corner[i]);
            let min = along().fold(f32::INFINITY, f32::min);
            let max = along().fold(f32::NEG_INFINITY, f32::max);
            // Triangles support characters slightly beside them too.
            let margin = 2.5 * EDGE_TOLERANCE * (max - min);
            min - margin <= *high && max + margin >= *low
        })
    }

    pub fn add_patch(&mut self, patch: &TerrainPatch) {
        const CELL: f64 = 2.0;
        let mul_xy = self.mul_xy as f64;
        for h in patch.heights.iter().flatten() {
            self.max_height = self.max_height.max(*h as f32);
        }
        for row in 0..4 {
            for col in 0..4 {
                let [x, y] = [
                    (patch.corner[0] + 2 * col as i32) as f32,
                    (patch.corner[1] + 2 * row as i32) as f32,
                ];
                if !self.is_near(&[[x, y, 0.0], [x + 2.0, y + 2.0, 0.0]]) {
                    continue;
                }
                let visual = patch.visual[2 * row][2 * col];
                let material = match visual & 0x3F {
                    4 => 0,
                    5 => 5,
                    2 => 2,
                    _ => 3 + (visual >> 15) as i32,
                };
                let x0 = ((patch.corner[0] as f64 + col as f64 * CELL) * mul_xy) as f32;
                let y0 = ((patch.corner[1] as f64 + row as f64 * CELL) * mul_xy) as f32;
                let x1 = (x0 as f64 + CELL * mul_xy) as f32;
                let y1 = (y0 as f64 + CELL * mul_xy) as f32;
                let z = |r: usize, c: usize| patch.heights[row + r][col + c] as f32 * self.mul_z;
                let v00 = [x0, y0, z(0, 0)];
                let v10 = [x1, y0, z(0, 1)];
                let v01 = [x0, y1, z(1, 0)];
                let v11 = [x1, y1, z(1, 1)];
                let triangles = if (patch.diag >> (row * 4 + col)) & 1 != 0 {
                    [[v01, v00, v10], [v01, v10, v11]]
                } else {
                    [[v00, v11, v01], [v00, v10, v11]]
                };
                for tri in triangles {
                    let triangle = Triangle::new(tri, tri, material, Origin::Terrain);
                    self.triangles.push(triangle);
                }
            }
        }
    }

    pub fn add_faces(&mut self, faces: &[Face]) {
        for face in faces {
            self.add_face(face, Origin::Mesh);
        }
    }

    fn add_face(&mut self, face: &Face, origin: Origin) {
        for [_, _, z] in face.corners {
            self.max_height = self.max_height.max(z);
        }
        if !self.is_near(&face.corners) {
            return;
        }
        let scale = |[x, y, z]: [f32; 3]| [x * self.mul_xy, y * self.mul_xy, z * self.mul_z];
        let tri = face.corners.map(scale);
        // C++ measures the plane from the last corner.
        let [a, b, c] = tri;
        let triangle = Triangle::new(tri, [c, a, b], face.material, origin);
        self.triangles.push(triangle);
    }

    /// Add a block. C++ makes its only box from the mesh `PicoCube.akm`.
    pub(super) fn add_block(&mut self, block: &Block, area: &Area) {
        for [low, high] in block.boxes() {
            let (min, max) = ([low[0], low[1]], [high[0], high[1]]);
            if !area.touches(min, max) || !area.touches_circle(min, max) {
                continue;
            }
            let corner =
                |signs: [i8; 3]| [0, 1, 2].map(|i| if signs[i] < 0 { low[i] } else { high[i] });
            for face in CUBE {
                let face = Face {
                    corners: face.map(corner),
                    material: 0,
                };
                self.add_face(&face, Origin::Block(block.item_id));
            }
            let scale = [self.mul_xy, self.mul_xy, self.mul_z];
            let scaled = [low, high].map(|corner| [0, 1, 2].map(|i| corner[i] * scale[i]));
            self.boxes.push(scaled);
        }
    }

    /// Whether the top of a block is below another block where it is nearest to `[x, y]`. C++
    /// lets characters step onto such tops, and so climb up the sides of stacks.
    fn is_covered(&self, top: &Triangle, x: f32, y: f32) -> bool {
        let z = top.max[2];
        let nearest = [
            x.clamp(top.min[0], top.max[0]),
            y.clamp(top.min[1], top.max[1]),
        ];
        let is_block = matches!(top.origin, Origin::Block(_));
        is_block
            && self.boxes.iter().any(|[low, high]| {
                low[2] <= z
                    && high[2] > z
                    && (0..2).all(|i| low[i] <= nearest[i] && nearest[i] <= high[i])
            })
    }

    /// The highest surface above `min` and up to `max` at a point in world units.
    pub(super) fn support_between(&self, x: f32, y: f32, min: f32, max: f32) -> Option<Support> {
        self.highest_support(x, y, |z| z > min && z <= max)
    }

    /// The slope below skis at `pos`, `None` in the air. Blocks count as level ground.
    pub(super) fn slope_below(&self, [x, y, z]: [f32; 3]) -> Option<[f32; 2]> {
        let support = self.support_between(x, y, z - ski::HOVER, z + ski::HOVER)?;
        if support.source == SupportSource::Block {
            return Some([0.0; 2]);
        }
        let height = |x: f32, y: f32, near: f32| {
            let (x, y) = (x * self.mul_xy, y * self.mul_xy);
            let ground = self.triangles.iter().filter(|t| {
                t.plane[2] > MIN_SUPPORT_NORMAL && !matches!(t.origin, Origin::Block(_))
            });
            let heights = ground.filter_map(|t| Some(t.height_at(x, y)? / self.mul_z));
            let slopes = heights.filter(|height| ski::is_slope(height - near));
            slopes.reduce(f32::max)
        };
        let feet = height(x, y, z).unwrap_or(support.z);
        let around = [
            height(x - ski::REACH, y, feet),
            height(x + ski::REACH, y, feet),
            height(x, y - ski::REACH, feet),
            height(x, y + ski::REACH, feet),
        ];
        Some(ski::slope(feet, around))
    }

    /// Raw height of the highest surface at a point in world units, at most `max` and at
    /// most `drop` below `z`.
    pub(super) fn floor_below(&self, [x, y, z]: [f32; 3], drop: f32, max: f32) -> Option<f32> {
        let floor = self.highest_support(x, y, |surface| {
            surface <= max && (-0.75..=drop).contains(&(z - surface))
        });
        floor.map(|support| support.z)
    }

    fn highest_support(&self, x: f32, y: f32, accepts: impl Fn(f32) -> bool) -> Option<Support> {
        let (x, y) = (x * self.mul_xy, y * self.mul_xy);
        let level = || {
            self.triangles
                .iter()
                .filter(|t| t.plane[2] > MIN_SUPPORT_NORMAL && !self.is_covered(t, x, y))
        };
        let surfaces = level().filter_map(|t| Some((t, t.height_at(x, y)?)));
        let boxes = level()
            .filter(|t| t.origin != Origin::Terrain)
            .filter(|t| {
                x >= t.min[0] - BOX_SUPPORT_MARGIN
                    && x <= t.max[0] + BOX_SUPPORT_MARGIN
                    && y >= t.min[1] - BOX_SUPPORT_MARGIN
                    && y <= t.max[1] + BOX_SUPPORT_MARGIN
            })
            .map(|t| (t, t.max[2]));

        let mut best: Option<Support> = None;
        for (triangle, height) in surfaces.chain(boxes) {
            let z = height / self.mul_z;
            if accepts(z) && best.is_none_or(|b| z > b.z) {
                best = Some(triangle.support(z));
            }
        }
        best
    }
}

/// The corners of the faces of `PicoCube.akm`, in its order.
const CUBE: [[[i8; 3]; 3]; 12] = [
    [[-1, -1, 1], [-1, 1, -1], [-1, -1, -1]],
    [[-1, 1, 1], [1, 1, -1], [-1, 1, -1]],
    [[1, 1, 1], [1, -1, -1], [1, 1, -1]],
    [[1, -1, 1], [-1, -1, -1], [1, -1, -1]],
    [[1, 1, -1], [-1, -1, -1], [-1, 1, -1]],
    [[-1, 1, 1], [1, -1, 1], [1, 1, 1]],
    [[-1, -1, 1], [-1, 1, 1], [-1, 1, -1]],
    [[-1, 1, 1], [1, 1, 1], [1, 1, -1]],
    [[1, 1, 1], [1, -1, 1], [1, -1, -1]],
    [[1, -1, 1], [-1, -1, 1], [-1, -1, -1]],
    [[1, 1, -1], [1, -1, -1], [-1, -1, -1]],
    [[-1, 1, 1], [-1, -1, 1], [1, -1, 1]],
];
