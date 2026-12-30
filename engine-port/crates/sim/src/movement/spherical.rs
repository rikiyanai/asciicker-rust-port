//! Moving on a map that covers a sphere. Port of `numabe/server/mp_step_s3.cpp` and of the
//! parts of `numabe/engine/matrix_curved.h` it needs.
//!
//! The ground is the unit sphere in three dimensions, up is a fourth one. The map covers it
//! like an azimuthal equidistant chart: straight lines through the anchor stay straight and
//! keep their length. The terrain and placed blocks are in the way, meshes are not. In C++ blocks
//! are not either.

use std::f64::consts::PI;

use super::soup::BOX_SUPPORT_MARGIN;
use super::step::{accelerate, fade_contact, limit_speed, rise_or_sink};
use super::*;

type Vec3 = [f64; 3];
type Vec4 = [f64; 4];

/// Side of the cells in which [`Sphere::around_land`] looks for water, in world units.
const LAND_CELL: i32 = 8;
/// Cells along each side of the square it looks at.
const LAND_CELLS: usize = 512;

/// The sphere that a map covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sphere {
    kappa: f32,
    anchor: [f32; 3],
}

/// Position and orientation on the unit sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpherePose {
    pub ground: [f64; 3],
    /// Where the x axis of the forces points. It is carried along, so that it depends on
    /// the way that was taken.
    pub east: [f64; 3],
}

impl Sphere {
    /// `kappa` is the curvature, 1 / radius², and has to be positive.
    pub fn new(kappa: f32, anchor: [f32; 3]) -> Option<Self> {
        (kappa > 0.0).then_some(Self { kappa, anchor })
    }

    /// The largest sphere that the land around the middle of a map covers completely.
    ///
    /// `patches` are the corners of the terrain patches in world units with the highest
    /// raw height of each. `None` without land. Port of C++ `SvrSetWorldGeometryMode`.
    pub fn around_land(patches: impl Iterator<Item = ([i32; 2], u16)>, water: f32) -> Option<Self> {
        let is_land = |height: u16| height > (water + 1.0) as u16;
        let land: Vec<[i32; 2]> = patches
            .filter(|(_, highest)| is_land(*highest))
            .map(|(corner, _)| corner)
            .collect();
        let middle = |axis: usize| {
            let along = || land.iter().map(|corner| corner[axis]);
            // C++ takes patches to be 4 wide here.
            Some(0.5 * (along().min()? as f64 + (along().max()? + 4) as f64))
        };
        let center = [middle(0)?, middle(1)?];

        let half = LAND_CELLS as i32 * LAND_CELL / 2;
        let mut has_land = vec![false; LAND_CELLS * LAND_CELLS];
        for corner in &land {
            let [x, y] = corner.map(|c| (c + half) / LAND_CELL);
            let cells = 0..LAND_CELLS as i32;
            if cells.contains(&x) && cells.contains(&y) {
                has_land[y as usize * LAND_CELLS + x as usize] = true;
            }
        }
        let [cx, cy] = center.map(|c| ((c + half as f64) / LAND_CELL as f64) as i32);
        let nearest_water = has_land
            .iter()
            .enumerate()
            .filter(|(_, has_land)| !**has_land)
            .map(|(i, _)| {
                let [x, y] = [i % LAND_CELLS, i / LAND_CELLS].map(|v| v as i32);
                let [dx, dy] = [x - cx, y - cy].map(|d| (d * LAND_CELL) as f64);
                dx * dx + dy * dy
            })
            .fold(1.0e18, f64::min);
        let radius = nearest_water.sqrt().max(1.0) / PI;
        let [x, y] = center.map(|c| c as f32);
        Self::new((1.0 / (radius * radius)) as f32, [x, y, water])
    }

    pub fn kappa(&self) -> f32 {
        self.kappa
    }

    /// The place of the map that is not distorted, at the height of the water.
    pub fn anchor(&self) -> [f32; 3] {
        self.anchor
    }

    pub fn radius(&self) -> f64 {
        (1.0 / (self.kappa as f64).sqrt()) as f32 as f64
    }

    /// The way between two positions along the sphere in world units.
    pub fn distance(&self, a: [f32; 3], b: [f32; 3]) -> f32 {
        let [a, b] = [a, b].map(|p| {
            let up = (p[2] as f64 - self.anchor[2] as f64) / HEIGHT_SCALE as f64;
            self.embed(
                (p[0] - self.anchor[0]) as f64,
                (p[1] - self.anchor[1]) as f64,
                up,
            )
        });
        let length = |v: Vec4| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let difference = length(std::array::from_fn(|i| a[i] - b[i]));
        let sum = length(std::array::from_fn(|i| a[i] + b[i]));
        (2.0 * difference.atan2(sum) * self.radius()) as f32
    }

    /// The pose of someone at `[x, y]` on the map who did not walk yet.
    pub fn pose_at(&self, x: f32, y: f32) -> SpherePose {
        let cx = x as f64 - self.anchor[0] as f64;
        let cy = y as f64 - self.anchor[1] as f64;
        let [gx, gy, gz, _] = self.embed(cx, cy, 0.0);
        let (rho, dx, dy) = polar(cx, cy);
        let (sin, cos) = (rho / self.radius()).sin_cos();
        let outward = [cos * dx, cos * dy, -sin];
        let across = [-dy, dx, 0.0];
        let east: Vec3 = std::array::from_fn(|i| dx * outward[i] - dy * across[i]);
        SpherePose {
            ground: [gx, gy, gz],
            east: normalized(east),
        }
    }

    /// Where a point on the unit sphere is on the map.
    pub fn chart(&self, [x, y, z]: Vec3) -> [f64; 2] {
        let across = (x * x + y * y).sqrt();
        let rho = across.atan2(z) * self.radius();
        let [cx, cy] = if across > 1e-12 {
            [rho * x / across, rho * y / across]
        } else {
            [0.0; 2]
        };
        [cx + self.anchor[0] as f64, cy + self.anchor[1] as f64]
    }

    /// The point at `[cx, cy]` from the anchor and `up` world units above the ground.
    fn embed(&self, cx: f64, cy: f64, up: f64) -> Vec4 {
        let (rho, dx, dy) = polar(cx, cy);
        let (sin, cos) = (rho / self.radius()).sin_cos();
        let (sin_up, cos_up) = (up / self.radius()).sin_cos();
        [cos_up * sin * dx, cos_up * sin * dy, cos_up * cos, sin_up]
    }
}

/// Length and direction of `[x, y]`.
fn polar(x: f64, y: f64) -> (f64, f64, f64) {
    let length = (x * x + y * y).sqrt();
    if length > 1e-12 {
        (length, x / length, y / length)
    } else {
        (length, 1.0, 0.0)
    }
}

impl SpherePose {
    /// Remove the part of `east` that points up, which grows from rounding.
    fn straightened(self) -> Self {
        let up = dot(self.ground, self.east);
        let east = std::array::from_fn(|i| self.east[i] - up * self.ground[i]);
        Self {
            east: normalized(east),
            ..self
        }
    }

    pub fn north(&self) -> [f64; 3] {
        let (g, e) = (self.ground, self.east);
        [
            g[1] * e[2] - g[2] * e[1],
            g[2] * e[0] - g[0] * e[2],
            g[0] * e[1] - g[1] * e[0],
        ]
    }

    /// This pose after the shortest way to another point on the unit sphere.
    pub fn carried_to(&self, ground: [f64; 3]) -> Self {
        let along = dot(self.ground, ground);
        let ahead: Vec3 = std::array::from_fn(|i| ground[i] - along * self.ground[i]);
        let across = dot(ahead, ahead).sqrt();
        if across < 1e-12 {
            return *self;
        }
        let direction = ahead.map(|v| v / across);
        self.moved(direction, across.atan2(along)).straightened()
    }

    /// Go along the great circle with the unit `direction`, by an `angle`.
    fn moved(&self, direction: Vec3, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        let (g, t) = (self.ground, direction);
        let ground: Vec3 = std::array::from_fn(|i| cos * g[i] + sin * t[i]);
        let ahead: Vec3 = std::array::from_fn(|i| cos * t[i] - sin * g[i]);
        let along = dot(self.east, t);
        let up = dot(self.east, g);
        let east = std::array::from_fn(|i| {
            let in_plane = along * ahead[i] + up * ground[i];
            let across = self.east[i] - along * t[i] - up * g[i];
            in_plane + across
        });
        Self { ground, east }
    }
}

/// Move a character by one step. Its yaw is that of the input already.
pub(super) fn advance(
    state: &mut MoveState,
    input: &MoveInput,
    mount: Mount,
    world: &StepWorld,
    sphere: &Sphere,
) -> StepResult {
    let prev = state.clone();
    let pose = state
        .sphere
        .unwrap_or_else(|| sphere.pose_at(prev.pos[0], prev.pos[1]));
    let mut pose = pose.straightened();
    let ground_at = |pose: &SpherePose| {
        let [x, y] = sphere.chart(pose.ground);
        world.map.ground_below(x, y)
    };
    let blocks_at = |pose: &SpherePose, z| {
        let at = sphere.chart(pose.ground).map(|v| v as f32);
        BlocksAt::find(world.blocks, [at[0], at[1], z], mount)
    };

    // The buoyancy of the start counts for the depth, as in C++.
    let depth = ((world.water - prev.pos[2]) / height(mount)).clamp(0.0, 1.0);
    let on_skis = input.uses_skis(mount, depth);
    if on_skis {
        state.glide(input);
    } else {
        accelerate(state, input);
        limit_speed(state, input, mount, world.water, |_, _| {});
    }
    rise_or_sink(state, input, mount, world);

    let [vx, vy] = [state.vel[0] as f64, state.vel[1] as f64];
    let speed = (vx * vx + vy * vy).sqrt();
    let mut is_blocked = false;
    if speed > 1e-9 {
        let north = pose.north();
        let direction = std::array::from_fn(|i| (vx * pose.east[i] + vy * north[i]) / speed);
        let angle = speed * XY_SPEED as f64 * STEP_FRAMES as f64 / sphere.radius();
        let goal = pose.moved(direction, angle);
        let is_too_high = prev.is_grounded()
            && ground_at(&goal).is_some_and(|ground| ground - prev.pos[2] > HEIGHT_SCALE);
        is_blocked = is_too_high
            || blocks_at(&goal, prev.pos[2]).is_wall && !blocks_at(&pose, prev.pos[2]).is_wall;
        if !is_blocked {
            pose = goal.straightened();
        }
    }

    let mut z = prev.pos[2] + STEP_FRAMES * state.vel[2];
    let mut contact = 0.0;
    let mut support = None;
    let block = blocks_at(&pose, prev.pos[2]).support;
    let tops = [ground_at(&pose), block.map(|block| block.z)];
    let ground = tops.into_iter().flatten().reduce(f32::max);
    if let Some(ground) = ground.filter(|ground| z <= *ground) {
        support = block.filter(|block| block.z == ground);
        z = ground;
        state.vel[2] = state.vel[2].max(0.0);
        contact = 1.0;
    }
    if !input.fly && mount != Mount::Bee && z < world.water - 0.1 {
        z = world.water;
    }

    state.contact = (state.contact + contact).min(5.0);
    let landed = !prev.is_grounded() && state.is_grounded();
    if state.is_grounded() && input.jump {
        state.contact = 0.0;
        state.vel[2] = state.vel[2].max(0.0) + 10.0;
    }
    let grounded = state.is_grounded();
    fade_contact(&prev, state, contact);

    let [x, y] = sphere.chart(pose.ground);
    state.pos = [x as f32, y as f32, z];
    state.sphere = Some(pose);
    state.slope = 0.0;
    let mut speed = speed as f32;
    if is_blocked {
        state.vel[0] = 0.0;
        state.vel[1] = 0.0;
        speed = 0.0;
    }
    state.snow = None;
    if on_skis && contact > 0.0 {
        let around = [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]].map(|[x, y]: [f64; 2]| {
            let north = pose.north();
            let direction = std::array::from_fn(|i| x * pose.east[i] + y * north[i]);
            let angle = f64::from(ski::REACH) / sphere.radius();
            let height = ground_at(&pose.moved(direction, angle))?;
            ski::is_slope(height - z).then_some(height)
        });
        state.snow = Some(match support {
            None => ski::slope(z, around),
            Some(_) => [0.0; 2],
        });
    }
    if !on_skis {
        state.advance_walk(64.0 * speed);
    }
    StepResult {
        grounded,
        landed,
        speed,
        depth,
        support,
    }
}

/// What placed blocks are to somebody at a place of the map.
#[derive(Default)]
struct BlocksAt {
    /// The highest top that can be stepped on.
    support: Option<Support>,
    is_wall: bool,
}

impl BlocksAt {
    fn find(blocks: &[Block], [x, y, z]: [f32; 3], mount: Mount) -> Self {
        let margin = radius(mount) * BOX_SUPPORT_MARGIN;
        let mut found = Self::default();
        for block in blocks {
            for [low, high] in block.boxes() {
                let is_near = |v: f32, i: usize| v >= low[i] - margin && v <= high[i] + margin;
                if !is_near(x, 0) || !is_near(y, 1) {
                    continue;
                }
                let top = high[2];
                if top > z + HEIGHT_SCALE {
                    found.is_wall |= low[2] < z + height(mount);
                } else if found.support.is_none_or(|best| top > best.z) {
                    found.support = Some(Support {
                        source: SupportSource::Block,
                        z: top,
                        block: Some(block.item_id),
                    });
                }
            }
        }
        found
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalized(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt();
    if length > 1e-12 {
        v.map(|x| x / length)
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Flat;
    use super::*;
    use crate::catalog::{self, item_id};
    use crate::server::blocks::placed;

    const WATER: f32 = 55.0;

    /// Land of 11 by 11 patches around the origin.
    fn island() -> Sphere {
        let patches = (-6..=6).flat_map(|y| (-6..=6).map(move |x| [x * 8, y * 8]));
        let height = |[x, y]: [i32; 2]| if x.abs().max(y.abs()) < 48 { 80 } else { 55 };
        Sphere::around_land(patches.map(|p| (p, height(p))), WATER).expect("land")
    }

    #[test]
    fn the_sphere_is_as_large_as_the_land() {
        let sphere = island();
        assert_eq!(sphere.anchor(), [2.0, 2.0, WATER]);
        assert!((sphere.radius() - 48.0 / PI).abs() < 1e-3);
        let across = sphere.distance([2.0, 2.0, WATER], [12.0, 2.0, WATER]);
        assert!((across - 10.0).abs() < 1e-3, "{across}");
        assert!(Sphere::around_land([([0, 0], 55)].into_iter(), WATER).is_none());
    }

    #[test]
    fn poses_are_carried_along_great_circles() {
        let sphere = island();
        let start = sphere.pose_at(2.0, 2.0);
        assert_eq!(start.carried_to(start.ground), start);
        // Straight lines through the anchor of the map are great circles.
        for [x, y] in [[12.0, 2.0], [-20.0, 30.0]] {
            let (carried, goal) = (
                start.carried_to(sphere.pose_at(x, y).ground),
                sphere.pose_at(x, y),
            );
            for i in 0..3 {
                assert!((carried.ground[i] - goal.ground[i]).abs() < 1e-9);
                assert!((carried.east[i] - goal.east[i]).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn walking_ahead_leads_around_the_world() {
        let sphere = island();
        let world = StepWorld {
            map: &Flat(80),
            blocks: &[],
            sphere: Some(&sphere),
            water: WATER,
            time_us: 0,
        };
        let input = MoveInput {
            force: [0.0, 1.0, 0.0],
            ..Default::default()
        };
        let start = [2.0, 2.0, 80.0];
        let mut state = MoveState::standing(start);
        let mut nearest = f32::MAX;
        for i in 0..200 {
            state = step(&state, &input, Mount::None, &world).0;
            if i > 50 {
                nearest = nearest.min(sphere.distance(start, state.pos));
            }
        }
        assert!(nearest < 1.0, "came back only to {nearest}");
        assert_eq!(state.pos[2], 80.0);
    }

    #[test]
    fn blocks_are_solid() {
        let sphere = island();
        let highest = |id, turn| {
            let kind = catalog::item(id).unwrap().block.as_ref().unwrap();
            let blocks = [placed(kind, id, [2.0, 12.0, 80.0], turn)];
            let world = StepWorld {
                map: &Flat(80),
                blocks: &blocks,
                sphere: Some(&sphere),
                water: WATER,
                time_us: 0,
            };
            let input = MoveInput {
                force: [0.0, 1.0, 0.0],
                ..Default::default()
            };
            let mut state = MoveState::standing([2.0, 2.0, 80.0]);
            let mut highest = 0.0f32;
            for _ in 0..60 {
                state = step(&state, &input, Mount::None, &world).0;
                highest = highest.max(state.pos[2] - 80.0);
            }
            (highest, state.pos[1])
        };
        assert_eq!(highest(item_id::BLOCK, 0).0, 16.0);
        assert_eq!(highest(item_id::STEPS, 2).0, 40.0);
        for (id, turn, edge) in [
            (item_id::TALL_BLOCK, 0, 8.0),
            (item_id::STEPS, 0, 8.0),
            (item_id::PILLAR, 0, 11.0),
        ] {
            let (highest, end) = highest(id, turn);
            assert_eq!(highest, 0.0);
            assert!((edge - 3.0..edge).contains(&end), "{id}: {end}");
        }
    }
}
