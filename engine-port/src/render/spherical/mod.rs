//! Maps that cover a sphere, seen by somebody on it. Ported from C++
//! `numabe/engine/render/render_s3.cpp` and `world_s3.cpp`.
//!
//! Space is a sphere in four dimensions. The ground is where the fourth coordinate is 0, up
//! and down lead away from there. Light follows great circles, so there are two ways to
//! everything, a short one and the long one around the world. Each point is seen at the end
//! of the one that starts in front of the camera, and what is far away grows again.
//!
//! In the samples the place of the height is taken by a key that falls with the length of
//! the way.

mod angles;
mod meshes;
mod terrain;

use std::f64::consts::PI;
use std::time::Duration;

use asciicker_sim::movement::spherical::{Sphere, SpherePose};
use bevy::platform::time::Instant;

use super::parallel::par_each;
use super::sample_buffer::{Sample, SampleBuffer, spare_bits};
use super::scene_pass::{Band, Scene, SceneTiming, Strips};
use super::simd::vectorized;
use super::sprite_blit::SpritePlace;
use super::types::AnsiCell;
use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE};
use crate::terrain::patch_runtime::RuntimePatch;

use meshes::ProjectedMesh;
use terrain::{PATCHES, PatchChunk};

type Vec3 = [f64; 3];
type Vec4 = [f64; 4];

/// Depth key at the camera, and how much it falls per radian.
const NEAREST: f64 = 800_000.0;
const DEPTH_PER_RADIAN: f64 = 10_000.0;

/// Nothing is seen that is nearer to the camera, in world units.
const NEAR: f64 = 0.25;
/// Smallest part of a line of sight that points forward.
const MIN_FORWARD: f64 = 0.017;

/// Distance of the camera behind the player and its height, in world units.
const BEHIND: f64 = 3.0;
const HEIGHT: f64 = 1.8;
/// How far it looks down, in degrees.
const DOWN: f64 = 8.0;
/// Height of the eyes of the player.
const EYES: f64 = 1.6;
/// The player can not look farther up or down than this, in degrees.
const MAX_PITCH: f32 = 85.0;
/// Height of the horizon on the screen.
const HORIZON: f64 = 0.34;

/// Sprites are not drawn larger than this, in cells of the screen per cell.
const MAX_SPRITE_SCALE: f32 = 6.0;

const WATER_COLOR: u16 = 2 | 8 << 5 | 20 << 10;

/// Where the player is on a spherical map, and how to look at it from there. The height and
/// the yaw are those of the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Planet {
    pub sphere: Sphere,
    pub pose: SpherePose,
    pub first_person: bool,
    /// How far the player looks up in first person, in degrees.
    pub pitch: f32,
}

impl Planet {
    /// Where on the map one gets from here by walking straight on, in world units to the
    /// player's own east and north.
    pub fn ahead(&self, [east, north]: [f32; 2]) -> [f32; 2] {
        let way = [east, north].map(f64::from);
        let length = (way[0] * way[0] + way[1] * way[1]).sqrt();
        let (sin, cos) = (length / self.sphere.radius()).sin_cos();
        let (pose, to_north) = (&self.pose, self.pose.north());
        let part = if length > 0.0 { sin / length } else { 0.0 };
        let ground = from_fn(|i| {
            cos * pose.ground[i] + part * (way[0] * pose.east[i] + way[1] * to_north[i])
        });
        self.sphere.chart(ground).map(|v| v as f32)
    }

    /// The shortest way from here to a position on the map, as in `ahead`.
    pub fn way_to(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (from, to) = (self.pose.ground, self.sphere.pose_at(x, y).ground);
        let along = dot(from, to);
        let ahead: Vec3 = from_fn(|i| to[i] - along * from[i]);
        let across = dot(ahead, ahead).sqrt();
        if across < 1e-12 {
            return [0.0; 2];
        }
        let length = across.atan2(along) * self.sphere.radius() / across;
        [self.pose.east, self.pose.north()].map(|axis| (length * dot(ahead, axis)) as f32)
    }
}

/// A camera on the sphere.
#[derive(Debug, Clone)]
pub struct SphereView {
    radius: f64,
    anchor: [f64; 3],
    eye: Vec4,
    right: Vec4,
    up: Vec4,
    forward: Vec4,
    /// Samples per unit of the slope of a line of sight, across and up.
    focal: [f64; 2],
    /// Sample in the middle of the view.
    center: [f64; 2],
    /// Directions from the left, right, lower and upper side of the screen inwards. Behind the
    /// camera, where things are seen the long way, they lead outwards.
    sides: [Vec4; 4],
}

/// The way that the light takes from a point to the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Short,
    Long,
}

/// A point on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    way: Way,
    at: [f32; 2],
    key: f32,
}

impl Seen {
    /// Rounded position and depth key, as the rasterizer takes them.
    #[inline(always)]
    fn vertex(&self) -> [i32; 3] {
        [self.at[0], self.at[1], self.key].map(|v| (v + 0.5).floor() as i32)
    }
}

impl SphereView {
    /// `height` is the raw height of the player, `size` that of the sample buffer.
    pub fn new(
        planet: &Planet,
        height: f32,
        yaw: f32,
        size: [f64; 2],
        scene_shift: [i32; 2],
    ) -> Self {
        let radius = planet.sphere.radius();
        let anchor = planet.sphere.anchor().map(f64::from);
        let ground = normalized(planet.pose.ground);
        let off = dot(ground, planet.pose.east);
        let east = normalized(from_fn(|i| planet.pose.east[i] - off * ground[i]));
        let north = normalized(SpherePose { ground, east }.north());

        let (sin, cos) = (yaw as f64 * (PI / 180.0)).sin_cos();
        let mut ahead = normalized(from_fn(|i| -sin * east[i] + cos * north[i]));
        let mut right = normalized(from_fn(|i| cos * east[i] + sin * north[i]));
        let (mut below, height_above, pitch) = if planet.first_person {
            (
                ground,
                EYES,
                -planet.pitch.clamp(-MAX_PITCH, MAX_PITCH) as f64,
            )
        } else {
            (ground, HEIGHT, DOWN)
        };
        if !planet.first_person {
            let back = ahead.map(|v| -v);
            let (sin, cos) = (BEHIND / radius).sin_cos();
            below = normalized(from_fn(|i| cos * ground[i] + sin * back[i]));
            let arrived: Vec3 = from_fn(|i| cos * back[i] - sin * ground[i]);
            // What pointed back or up still does at the other end, the rest stays the same.
            let carried = |v: Vec3| {
                let [along, up] = [dot(v, back), dot(v, ground)];
                normalized(from_fn(|i| {
                    let across = v[i] - along * back[i] - up * ground[i];
                    across + along * arrived[i] + up * below[i]
                }))
            };
            (ahead, right) = (carried(ahead), carried(right));
        }

        let height = (height as f64 - anchor[2]) / HEIGHT_SCALE as f64 + height_above;
        let (sin, cos) = (height / radius).sin_cos();
        let lift = |v: Vec3, w: f64| [v[0], v[1], v[2], w];
        let away = lift(below.map(|v| -sin * v), cos);
        let ahead = lift(ahead, 0.0);
        let (sin_down, cos_down) = (pitch * (PI / 180.0)).sin_cos();
        let focal = 0.5 * size[0].max(size[1]);
        let shift = scene_shift.map(|cells| (cells * 2) as f64);
        let center = [
            (size[0] / 2.0).floor() + shift[0],
            size[1] * HORIZON + shift[1],
        ];
        let focal = [focal, 0.5 * focal];
        let right = lift(right, 0.0);
        let up = from_fn(|i| sin_down * ahead[i] + cos_down * away[i]);
        let forward = from_fn(|i| cos_down * ahead[i] - sin_down * away[i]);
        let side = |axis: usize, across: Vec4, is_far: bool| {
            let (turn, room) = if is_far {
                (-focal[axis], size[axis] - center[axis])
            } else {
                (focal[axis], center[axis])
            };
            let side: Vec4 = from_fn(|i| room * forward[i] + turn * across[i]);
            let inverse = 1.0 / dot4(side, side).sqrt();
            side.map(|v| v * inverse)
        };
        Self {
            radius,
            anchor,
            eye: lift(below.map(|v| cos * v), sin),
            right,
            up,
            forward,
            focal,
            center,
            sides: [
                side(0, right, false),
                side(0, right, true),
                side(1, up, false),
                side(1, up, true),
            ],
        }
    }

    /// The point above a position on the map with a raw height.
    fn embed(&self, [x, y, z]: [f32; 3]) -> Vec4 {
        let [cx, cy] = self.on_chart(x, y);
        let up = (z as f64 - self.anchor[2]) / HEIGHT_SCALE as f64;
        let rho = (cx * cx + cy * cy).sqrt();
        let [dx, dy] = if rho > 1e-12 {
            [cx / rho, cy / rho]
        } else {
            [1.0, 0.0]
        };
        let (sin, cos) = (rho / self.radius).sin_cos();
        let (sin_up, cos_up) = (up / self.radius).sin_cos();
        [cos_up * sin * dx, cos_up * sin * dy, cos_up * cos, sin_up]
    }

    /// Whether a point is on the same sample, at the same depth, if it is a bit elsewhere: as far
    /// as rounding its position and those of the points it is between can move it.
    fn is_certain(&self, point: Vec4, seen: &Seen) -> bool {
        const HALF_STEP: f64 = 0.5 * f32::EPSILON as f64;
        let [x, y, z] = self.anchor.map(f64::abs);
        let highest = 0.5 * PI * point[3].abs() * self.radius;
        let across = 2.0 * (PI * self.radius + x.max(y)) * HALF_STEP;
        let up = (highest + z / HEIGHT_SCALE as f64) * HALF_STEP;
        let moved = 3.0 * (across + up) / self.radius;
        let forward = dot4(point, self.forward).abs();
        let is_same = |value: f32, slack: f64| {
            let slack = slack + value.abs() as f64 * f32::EPSILON as f64;
            let [low, high] = [-slack, slack].map(|by| (value as f64 + by + 0.5).floor());
            low == high
        };
        let is_same_sample = (0..2).all(|axis| {
            let off = (seen.at[axis] as f64 - self.center[axis]).abs();
            is_same(seen.at[axis], moved * (self.focal[axis] + off) / forward)
        });
        is_same_sample && is_same(seen.key, moved * DEPTH_PER_RADIAN)
    }

    /// The point as C++ keeps it: as a position on the map, which has less precision. That can
    /// move it to the next sample.
    fn as_on_map(&self, point: Vec4) -> Vec4 {
        let up = point[3].clamp(-1.0, 1.0).asin();
        let cos_up = up.cos();
        if cos_up <= 1e-9 {
            return point;
        }
        let [x, y, z] = [0, 1, 2].map(|i| point[i] / cos_up);
        let across = (x * x + y * y).sqrt();
        let rho = across.atan2(z) * self.radius;
        let [cx, cy] = if across > 1e-12 {
            [rho * x / across, rho * y / across]
        } else {
            [0.0; 2]
        };
        let hc = HEIGHT_CELLS as f64;
        self.embed([
            ((cx + self.anchor[0]) * hc) as f32 / hc as f32,
            ((cy + self.anchor[1]) * hc) as f32 / hc as f32,
            (up * self.radius * HEIGHT_SCALE as f64 + self.anchor[2]) as f32,
        ])
    }

    fn on_chart(&self, x: f32, y: f32) -> [f64; 2] {
        [x as f64 - self.anchor[0], y as f64 - self.anchor[1]]
    }

    /// Whether a position on the map is not so far from the anchor that it would cover the
    /// sphere a second time.
    fn is_on_sphere(&self, x: f32, y: f32) -> bool {
        let [cx, cy] = self.on_chart(x, y);
        (cx * cx + cy * cy).sqrt() <= PI * self.radius * (1.0 + 1e-6)
    }

    /// `None` if a point is beside or too near to the camera.
    fn see(&self, point: Vec4) -> Option<Seen> {
        Some(self.look(point)?.0)
    }

    /// See a point, with the length of the way in world units.
    fn look(&self, point: Vec4) -> Option<(Seen, f32)> {
        let [right, up, forward, near] =
            [self.right, self.up, self.forward, self.eye].map(|axis| dot4(point, axis));
        let arc = near.clamp(-1.0, 1.0).acos();
        let length = (right * right + up * up + forward * forward).sqrt();
        if length <= 1e-9 || arc * self.radius < NEAR || forward.abs() < MIN_FORWARD * length {
            return None;
        }
        // The light from a point behind the camera arrives in front of it the other way.
        let (way, arc) = if forward > 0.0 {
            (Way::Short, arc)
        } else {
            (Way::Long, 2.0 * PI - arc)
        };
        let inverse = 1.0 / forward;
        let seen = Seen {
            way,
            at: [
                (self.center[0] + self.focal[0] * right * inverse) as f32,
                (self.center[1] + self.focal[1] * up * inverse) as f32,
            ],
            key: (NEAREST - arc * DEPTH_PER_RADIAN) as f32,
        };
        Some((seen, (arc * self.radius) as f32))
    }

    /// [`see`](Self::see) for up to `BLOCK` points, faster than one by one.
    #[inline(always)]
    fn see_block(&self, points: &[Vec4], seen: &mut [Option<Seen>]) {
        let count = points.len().min(seen.len()).min(BLOCK);
        let (points, seen) = (&points[..count], &mut seen[..count]);
        let (mut x, mut y, mut keys) = ([0.0; BLOCK], [0.0; BLOCK], [0.0; BLOCK]);
        // Integers as large as the floats that decide about them, so the loop has one width.
        let mut are_seen = [0u64; BLOCK];
        let mut are_long = [0u64; BLOCK];
        let mut are_certain = [0u64; BLOCK];
        for (i, &point) in points.iter().enumerate() {
            let [right, up, forward, near] =
                [self.right, self.up, self.forward, self.eye].map(|axis| dot4(point, axis));
            let arc = angles::acos(near.clamp(-1.0, 1.0));
            let length = (right * right + up * up + forward * forward).sqrt();
            let is_ahead = forward > 0.0;
            let way = if is_ahead { arc } else { 2.0 * PI - arc };
            let (key, is_certain) = angles::rounded(NEAREST - way * DEPTH_PER_RADIAN, KEY_ERROR);
            let inverse = 1.0 / forward;
            x[i] = (self.center[0] + self.focal[0] * right * inverse) as f32;
            y[i] = (self.center[1] + self.focal[1] * up * inverse) as f32;
            keys[i] = key;
            let is_seen = (length > 1e-9) & (forward.abs() >= MIN_FORWARD * length);
            are_seen[i] = (is_seen & (arc * self.radius >= NEAR)) as u64;
            are_long[i] = !is_ahead as u64;
            let is_clear = (arc * self.radius - NEAR).abs() > self.radius * angles::ERROR;
            are_certain[i] = (is_certain & is_clear) as u64;
        }
        for (i, seen) in seen.iter_mut().enumerate() {
            *seen = if are_certain[i] == 0 {
                self.see(points[i])
            } else {
                (are_seen[i] != 0).then_some(Seen {
                    way: if are_long[i] != 0 {
                        Way::Long
                    } else {
                        Way::Short
                    },
                    at: [x[i], y[i]],
                    key: keys[i],
                })
            };
        }
    }

    /// Whether a box on the map is outside of the screen, both ways. `axes` is 1 if only left
    /// and right count.
    #[inline(always)]
    fn is_outside(&self, bounds: &Bounds, axes: usize) -> bool {
        let sides = self.sides.map(|side| dot4(bounds.middle, side));
        let sides = &sides[..2 * axes];
        sides.iter().any(|&side| side < -bounds.reach)
            && sides.iter().any(|&side| side > bounds.reach)
    }

    /// See a position on the map with a raw height.
    fn see_position(&self, pos: [f32; 3]) -> Option<Seen> {
        self.is_on_sphere(pos[0], pos[1])
            .then(|| self.see(self.embed(pos)))?
    }

    /// Unrounded sample and depth key of a position with a raw height, for what belongs to it
    /// on the screen. `None` if it is only seen the long way around.
    pub(super) fn project(&self, pos: [f32; 3]) -> Option<([f32; 2], f32)> {
        let seen = self.see_position(pos)?;
        (seen.way == Way::Short).then_some((seen.at, seen.key))
    }

    pub(super) fn project_sprite(&self, pos: [f32; 3]) -> Option<SpritePlace> {
        if !self.is_on_sphere(pos[0], pos[1]) {
            return None;
        }
        let (seen, dist) = self.look(self.embed(pos))?;
        let [x, y, key] = seen.vertex();
        // Around the world and halfway around, things look as large as nearby.
        let arc = arc(seen.key) as f32;
        let arc = arc.min(2.0 * std::f32::consts::PI - arc);
        let sin = arc.sin().abs();
        let scale = if sin > 1e-3 {
            arc / sin
        } else {
            MAX_SPRITE_SCALE
        };
        Some(SpritePlace {
            sample: [x, y],
            height: key,
            dist,
            scale: (scale.clamp(1.0, MAX_SPRITE_SCALE) + 0.5) as i32,
            is_upside_down: is_upside_down(seen.key),
        })
    }

    /// Slope of the line of sight through the middle of a column (axis 0) or row of samples.
    #[inline(always)]
    fn slope(&self, axis: usize, i: i32) -> f64 {
        (i as f64 + 0.5 - self.center[axis]) / self.focal[axis]
    }

    /// Angle after which a line of sight, whose direction has the fourth coordinate `up`,
    /// first gets to where the fourth coordinate is `level`.
    fn way_to_level(&self, up: f64, level: f64) -> f64 {
        let here = self.eye[3];
        let highest = (here * here + up * up).sqrt();
        if highest <= 1e-12 {
            return f64::INFINITY;
        }
        let peak = up.atan2(here);
        let to_level = (level / highest).clamp(-1.0, 1.0).acos();
        let [a, b] = [peak + to_level, peak - to_level].map(|arc| arc.rem_euclid(2.0 * PI));
        let first = a.min(b);
        if first * self.radius < NEAR {
            a.max(b)
        } else {
            first
        }
    }

    /// Depth key of water in the direction `up`, as in `way_to_level`, and whether it is
    /// certain to be the same as with that.
    #[inline(always)]
    fn key_of_level(&self, up: f64, level: f64) -> (f32, bool) {
        let here = self.eye[3];
        let highest = (here * here + up * up).sqrt();
        let peak = angles::atan2(up, here);
        let to_level = angles::acos((level / highest).clamp(-1.0, 1.0));
        let turned = |arc: f64| if arc < 0.0 { arc + 2.0 * PI } else { arc };
        let (a, b) = (turned(peak + to_level), turned(peak - to_level));
        let (first, last) = (a.min(b), a.max(b));
        let is_near = first * self.radius < NEAR;
        let way = if is_near { last } else { first };
        let (key, is_certain) = angles::rounded(NEAREST - way * DEPTH_PER_RADIAN, KEY_ERROR);
        // Near these values a small difference leads somewhere else.
        let error = 4.0 * angles::ERROR;
        let is_clear = (highest > 1e-9)
            & (first > error)
            & (last < 2.0 * PI - error)
            & ((first * self.radius - NEAR).abs() > error * self.radius);
        (key, is_certain & is_clear)
    }
}

/// Points that are seen at once.
const BLOCK: usize = 32;
/// More than depth keys differ if the angles in them do.
const KEY_ERROR: f64 = 4.0 * angles::ERROR * DEPTH_PER_RADIAN;

/// A box on the map, given by its ends along each axis with raw heights, and where it is.
struct Bounds {
    ends: [[f32; 2]; 3],
    middle: Vec4,
    /// Nothing in it is farther from the middle, in radians.
    reach: f64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            ends: [[f32::NAN; 2]; 3],
            middle: [0.0; 4],
            reach: 0.0,
        }
    }
}

impl Bounds {
    /// Keep the box if it is the same as before, because finding out where it is takes long.
    #[inline(always)]
    fn update(&mut self, view: &SphereView, ends: [[f32; 2]; 3]) {
        /// For what is rounded.
        const MARGIN: f64 = 0.01;

        if self.ends == ends {
            return;
        }
        let half = ends.map(|[min, max]| 0.5 * (max - min) as f64);
        // Nothing is farther away on the sphere than on the map.
        let reach = half[0].hypot(half[1]) + half[2] / HEIGHT_SCALE as f64;
        *self = Self {
            ends,
            middle: view.embed(ends.map(|[min, max]| 0.5 * (min + max))),
            reach: reach / view.radius + MARGIN,
        };
    }
}

/// Water at one height, which hides what is behind it.
struct Water {
    /// The fourth coordinate of its surface.
    level: f64,
    /// Slope of the lines of sight in the columns of samples, and what the waves add there.
    across: Vec<f64>,
    waves: Vec<f64>,
}

impl Water {
    /// `None` without water.
    fn new(view: &SphereView, height: f32, width: i32) -> Option<Self> {
        let across: Vec<f64> = (0..width).map(|x| view.slope(0, x)).collect();
        height.is_finite().then(|| Self {
            level: ((height as f64 - view.anchor[2]) / HEIGHT_SCALE as f64 / view.radius).sin(),
            waves: across.iter().map(|dx| (11.0 * dx + 0.7).sin()).collect(),
            across,
        })
    }

    /// Fill what is not hidden in a row of samples.
    #[inline(always)]
    fn draw_row(&self, view: &SphereView, y: i32, row: &mut [Sample]) {
        const COLUMNS: usize = 64;

        let dy = view.slope(1, y);
        let wave = (13.0 * dy + 2.1).sin();
        let columns = self.across.chunks(COLUMNS).zip(self.waves.chunks(COLUMNS));
        for (samples, (across, waves)) in row.chunks_mut(COLUMNS).zip(columns) {
            let mut ups = [0.0; COLUMNS];
            let mut keys = [0.0f32; COLUMNS];
            let mut are_certain = [0u64; COLUMNS];
            for (i, &dx) in across.iter().enumerate() {
                let ray: Vec4 = from_fn(|i| dx * view.right[i] + dy * view.up[i] + view.forward[i]);
                ups[i] = ray[3] / dot4(ray, ray).sqrt();
                let (key, is_certain) = view.key_of_level(ups[i], self.level);
                keys[i] = key;
                are_certain[i] = is_certain as u64;
            }
            for (i, sample) in samples.iter_mut().enumerate() {
                let key = if are_certain[i] != 0 {
                    keys[i]
                } else {
                    let way = view.way_to_level(ups[i], self.level);
                    (NEAREST - way * DEPTH_PER_RADIAN) as f32
                };
                if sample.height >= key {
                    continue;
                }
                let diffuse = (130.0 + 35.0 * (waves[i] + wave)) as i32;
                *sample = Sample {
                    visual: WATER_COLOR,
                    diffuse: diffuse.clamp(40, 255) as u8,
                    spare: spare_bits::MESH_FLAG,
                    height: key,
                };
            }
        }
    }
}

/// Memory that the next frame uses again. Most of it is where things are on the sphere, which
/// does not depend on the camera.
#[derive(Default)]
pub struct SphereMemory {
    /// Radius and anchor of the sphere.
    sphere: Option<(f64, [f64; 3])>,
    patches: Vec<PatchChunk>,
    meshes: Vec<ProjectedMesh>,
}

/// Draw terrain, meshes and water on `buffer`, whatever is there.
///
/// As in `scene_pass`, everything is projected first, and then every band of rows is drawn from
/// start to end.
pub(super) fn draw(
    view: &SphereView,
    scene: &Scene,
    buffer: &mut SampleBuffer,
    memory: &mut SphereMemory,
) -> SceneTiming {
    let start = Instant::now();
    let size = [buffer.width, buffer.height].map(|v| v as i32);
    let sphere = Some((view.radius, view.anchor));
    if memory.sphere != sphere {
        *memory = SphereMemory {
            sphere,
            ..Default::default()
        };
    }
    let patches = terrain::project(view, scene, size, &mut memory.patches);
    let meshes = meshes::project(view, scene, size, &mut memory.meshes);
    let water = Water::new(view, scene.water, size[0]);
    let project = start.elapsed();

    let start = Instant::now();
    let world = Projected {
        patches: &patches,
        chunks: &memory.patches,
        meshes: &memory.meshes[..meshes],
        water: water.as_ref(),
    };
    let mut bands = Band::split(buffer);
    par_each(&mut bands, |band| draw_band(view, &world, size[0], band));
    SceneTiming::of_bands(project, start.elapsed(), &bands)
}

/// What there is to draw.
struct Projected<'a> {
    patches: &'a [&'a RuntimePatch],
    chunks: &'a [PatchChunk],
    meshes: &'a [ProjectedMesh],
    water: Option<&'a Water>,
}

vectorized! {
    fn draw_band(view: &SphereView, world: &Projected<'_>, width: i32, band: &mut Band<'_>) {
        /// What is seen the long way has smaller keys. Marks can be a little in front of it.
        const FAR: f64 = NEAREST - PI * DEPTH_PER_RADIAN + 2.0 * HEIGHT_SCALE as f64;

        let rows = band.first_row..band.first_row + band.samples.len() as i32 / width;
        let mut start = Instant::now();
        let mut lap = |time: &mut Duration| {
            let now = Instant::now();
            *time += now - start;
            start = now;
        };
        band.samples.fill(Sample::clear_state());
        lap(&mut band.timing.clear);

        for way in [Way::Short, Way::Long] {
            let strips = match way {
                Way::Short => Strips::all(width),
                Way::Long => Strips::below(band.samples, width, FAR as f32),
            };
            if strips.are_closed() {
                break;
            }
            for (chunk, patches) in world.chunks.iter().zip(world.patches.chunks(PATCHES)) {
                chunk.draw_rows(patches, band.samples, width, rows.clone(), way, &strips);
            }
            lap(&mut band.timing.terrain);
            for mesh in world.meshes.iter().filter(|mesh| mesh.way == Some(way)) {
                let water = f32::NEG_INFINITY;
                let shapes = &mesh.shapes;
                shapes.draw_rows(band.samples, width, rows.clone(), water, false, &strips);
            }
            lap(&mut band.timing.meshes);
            // Water that is nearer than what is seen the long way is there already.
            if way == Way::Short && let Some(water) = world.water {
                let samples = band.samples.chunks_exact_mut(width as usize);
                for (y, row) in rows.clone().zip(samples) {
                    water.draw_row(view, y, row);
                }
                lap(&mut band.timing.reflection);
            }
        }
    }
}

/// Turn the glyphs of materials around where the world is seen upside down. Cells with meshes
/// show their samples, which are upside down already. The cells begin at `first_row`.
#[inline(always)]
pub(super) fn flip_glyphs(
    cells: &mut [AnsiCell],
    width: usize,
    first_row: usize,
    samples: &SampleBuffer,
) {
    let stride = samples.width as usize;
    for (i, cell) in cells.iter_mut().enumerate() {
        let first = 2 + 2 * (i % width) + (2 + 2 * (first_row + i / width)) * stride;
        let quadrants = [first, first + 1, first + stride, first + stride + 1];
        let quadrants = quadrants.map(|i| &samples.samples[i]);
        let upside_down = quadrants.iter().filter(|s| is_upside_down(s.height));
        if upside_down.count() >= 2 && !quadrants.iter().any(|s| s.is_mesh()) {
            cell.gl = flipped_glyph(cell.gl);
        }
    }
}

/// The glyph that looks like `glyph` upside down, if there is one.
pub(super) fn flipped_glyph(glyph: u8) -> u8 {
    match glyph {
        b'^' => b'v',
        b'v' | b'V' => b'^',
        b'/' => b'\\',
        b'\\' => b'/',
        b',' => b'`',
        b'`' => b',',
        220 => 223,
        223 => 220,
        218 => 192,
        192 => 218,
        191 => 217,
        217 => 191,
        _ => glyph,
    }
}

/// Angle that the light with a depth key has travelled.
#[inline(always)]
fn arc(key: f32) -> f64 {
    (NEAREST - key as f64) / DEPTH_PER_RADIAN
}

/// Whether the light has crossed that from the opposite side of the world.
#[inline(always)]
fn is_upside_down(key: f32) -> bool {
    let arc = arc(key);
    arc > 0.5 * PI && arc < 1.5 * PI
}

#[inline(always)]
fn from_fn<const N: usize>(f: impl FnMut(usize) -> f64) -> [f64; N] {
    std::array::from_fn(f)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline(always)]
fn dot4(a: Vec4, b: Vec4) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

fn normalized(v: Vec3) -> Vec3 {
    let inverse = 1.0 / dot(v, v).sqrt();
    v.map(|v| v * inverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f64; 2] = [484.0, 274.0];

    fn planet(x: f32, y: f32) -> Planet {
        let sphere = Sphere::new(1.0 / 3600.0, [5.0, -5.0, 55.0]).unwrap();
        Planet {
            sphere,
            pose: sphere.pose_at(x, y),
            first_person: false,
            pitch: 0.0,
        }
    }

    #[test]
    fn walking_the_shortest_way_arrives() {
        let planet = planet(40.0, 20.0);
        for goal in [[40.0, 20.0], [-30.0, 25.0], [90.0, -80.0]] {
            let way = planet.way_to(goal);
            let arrived = planet.ahead(way);
            assert!(
                (0..2).all(|i| (arrived[i] - goal[i]).abs() < 1e-3),
                "{arrived:?} instead of {goal:?}"
            );
        }
    }

    #[test]
    fn everything_is_seen_in_front_one_way_or_the_other() {
        let planet = planet(5.0, -5.0);
        let view = SphereView::new(&planet, 55.0, 0.0, SIZE, [0, 0]);
        let look = |pos| view.look(view.embed(pos)).unwrap();
        let (ahead, ahead_dist) = look([5.0, 15.0, 55.0]);
        let (behind, behind_dist) = look([5.0, -45.0, 55.0]);
        assert_eq!((ahead.way, behind.way), (Way::Short, Way::Long));
        // The camera is a little behind the player.
        assert!((ahead_dist - 23.0).abs() < 0.2, "{}", ahead_dist);
        let around = 2.0 * std::f32::consts::PI * 60.0;
        assert!(
            (behind_dist - (around - 37.0)).abs() < 0.2,
            "{}",
            behind_dist
        );
        assert!((ahead.at[0] - 242.0).abs() < 0.01 && (behind.at[0] - 242.0).abs() < 0.01);
        assert!(view.project([5.0, -45.0, 55.0]).is_none());
    }

    #[test]
    fn nothing_on_the_screen_is_outside() {
        let planet = planet(40.0, 20.0);
        let view = SphereView::new(&planet, 60.0, 70.0, SIZE, [0, 0]);
        let is_on_screen = |pos| {
            let seen = view.see_position(pos);
            seen.is_some_and(|s| (0..2).all(|i| s.at[i] >= 0.0 && (s.at[i] as f64) < SIZE[i]))
        };
        let mut outside = 0;
        for (x, y) in (-20..20).flat_map(|y| (-20..20).map(move |x| (x, y))) {
            let ends = [x, y].map(|v| [v as f32 * 8.0, v as f32 * 8.0 + 8.0]);
            let ends = [ends[0], ends[1], [50.0, 150.0]];
            let mut bounds = Bounds::default();
            bounds.update(&view, ends);
            if view.is_outside(&bounds, 2) {
                outside += 1;
                for corner in 0..8 {
                    let pos = std::array::from_fn(|i| ends[i][corner >> i & 1]);
                    assert!(!is_on_screen(pos), "{pos:?}");
                }
            }
        }
        assert!(outside > 400, "only {outside} of 1600");
    }

    #[test]
    fn many_points_are_seen_like_single_ones() {
        let planet = planet(40.0, 20.0);
        for yaw in 0..24 {
            let view = SphereView::new(&planet, 60.0, 15.0 * yaw as f32, SIZE, [0, 0]);
            for i in 0..200 {
                // All around the player, from much nearer than `NEAR` on.
                let points: Vec<Vec4> = (0..BLOCK)
                    .map(|j| {
                        let (sin, cos) = (j as f32 * 0.21 + i as f32).sin_cos();
                        let way = 1.05f32.powi(i) * 0.01;
                        view.embed([40.0 + way * sin, 20.0 + way * cos, 50.0 + 2.0 * j as f32])
                    })
                    .chain([view.eye])
                    .collect();
                for points in points.chunks(BLOCK) {
                    let mut seen = [None; BLOCK];
                    view.see_block(points, &mut seen);
                    for (&point, seen) in points.iter().zip(seen) {
                        assert_eq!(seen, view.see(point), "{point:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn water_is_as_far_away_as_its_level() {
        let planet = planet(40.0, 20.0);
        let mut certain = 0;
        for height in [40.0, 60.0, 90.0, 2000.0] {
            let view = SphereView::new(&planet, height, 0.0, SIZE, [0, 0]);
            // The last level is the one of the camera, where it is never certain.
            for level in [-0.01, 0.0, 0.002, view.eye[3]] {
                for i in -10_000..=10_000 {
                    let up = i as f64 / 10_000.0;
                    let (key, is_certain) = view.key_of_level(up, level);
                    if is_certain {
                        certain += 1;
                        let way = view.way_to_level(up, level);
                        let expected = (NEAREST - way * DEPTH_PER_RADIAN) as f32;
                        assert_eq!(key, expected, "{height} {level} {up}");
                    }
                }
            }
        }
        assert!(certain > 240_000, "only {certain} of 240012");
    }

    #[test]
    fn looking_up_moves_things_down_in_first_person() {
        let height = |pitch| {
            let planet = Planet {
                first_person: true,
                pitch,
                ..planet(5.0, -5.0)
            };
            let view = SphereView::new(&planet, 55.0, 0.0, SIZE, [0, 0]);
            view.project([5.0, 15.0, 55.0]).unwrap().0[1]
        };
        assert!(height(20.0) < height(0.0) && height(0.0) < height(-20.0));
    }
}
