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

mod meshes;
mod terrain;

use std::f64::consts::PI;

use asciicker_sim::movement::spherical::{Sphere, SpherePose};

use super::assembly::MeshRegistry;
use super::camera::GameCamera;
use super::mesh_shader::MeshInstance;
use super::parallel::par_rows;
use super::sample_buffer::{Sample, SampleBuffer, spare_bits};
use super::sprite_blit::SpritePlace;
use super::types::AnsiCell;
use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;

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
#[derive(Debug, Clone, Copy)]
struct Seen {
    way: Way,
    at: [f32; 2],
    /// Length of the way in world units.
    dist: f32,
    key: f32,
}

impl Seen {
    /// Rounded position and depth key, as the rasterizer takes them.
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
        Some(Seen {
            way,
            at: [
                (self.center[0] + self.focal[0] * right * inverse) as f32,
                (self.center[1] + self.focal[1] * up * inverse) as f32,
            ],
            dist: (arc * self.radius) as f32,
            key: (NEAREST - arc * DEPTH_PER_RADIAN) as f32,
        })
    }

    /// Whether a box on the map is outside of the screen, both ways. It is given by its ends
    /// along each axis, with raw heights. `axes` is 1 if only left and right count.
    fn is_outside(&self, ends: [[f32; 2]; 3], axes: usize) -> bool {
        /// For what is rounded.
        const MARGIN: f64 = 0.01;

        let point = self.embed(ends.map(|[min, max]| 0.5 * (min + max)));
        let half = ends.map(|[min, max]| 0.5 * (max - min) as f64);
        // Nothing is farther away on the sphere than on the map.
        let reach = half[0].hypot(half[1]) + half[2] / HEIGHT_SCALE as f64;
        let reach = reach / self.radius + MARGIN;
        let sides = &self.sides[..2 * axes];
        sides.iter().any(|&side| dot4(point, side) < -reach)
            && sides.iter().any(|&side| dot4(point, side) > reach)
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
        let seen = self.see_position(pos)?;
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
            dist: seen.dist,
            scale: (scale.clamp(1.0, MAX_SPRITE_SCALE) + 0.5) as i32,
            is_upside_down: is_upside_down(seen.key),
        })
    }

    /// Fill what is not hidden with water at a raw height.
    fn draw_water(&self, buf: &mut [Sample], width: usize, water: f32) {
        const BAND_ROWS: usize = 16;

        let height = (water as f64 - self.anchor[2]) / HEIGHT_SCALE as f64;
        let level = (height / self.radius).sin();
        let slope = |axis: usize, i: usize| (i as f64 + 0.5 - self.center[axis]) / self.focal[axis];
        let across: Vec<f64> = (0..width).map(|x| slope(0, x)).collect();
        let waves: Vec<f64> = across.iter().map(|dx| (11.0 * dx + 0.7).sin()).collect();
        par_rows(buf, width, BAND_ROWS, |first_row, band| {
            for (i, row) in band.chunks_exact_mut(width).enumerate() {
                let dy = slope(1, first_row + i);
                let wave = (13.0 * dy + 2.1).sin();
                for ((sample, &dx), across_wave) in row.iter_mut().zip(&across).zip(&waves) {
                    let ray: Vec4 =
                        from_fn(|i| dx * self.right[i] + dy * self.up[i] + self.forward[i]);
                    let ray_up = ray[3] / dot4(ray, ray).sqrt();
                    let key =
                        (NEAREST - self.way_to_level(ray_up, level) * DEPTH_PER_RADIAN) as f32;
                    if sample.height >= key {
                        continue;
                    }
                    let diffuse = (130.0 + 35.0 * (across_wave + wave)) as i32;
                    *sample = Sample {
                        visual: WATER_COLOR,
                        diffuse: diffuse.clamp(40, 255) as u8,
                        spare: spare_bits::MESH_FLAG,
                        height: key,
                    };
                }
            }
        });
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
}

/// Draw terrain, meshes and water as `camera` sees them.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    view: &SphereView,
    camera: &GameCamera,
    samples: &mut SampleBuffer,
    terrain: &RuntimeTerrain,
    world: &RuntimeWorld,
    registry: &MeshRegistry,
    placed: &[MeshInstance],
    water: f32,
) {
    let size = [samples.width, samples.height].map(|v| v as i32);
    let buf = &mut samples.samples;
    let patches = terrain::project(view, camera, terrain, size);
    let meshes = meshes::project(view, camera, world, registry, placed, size);
    for way in [Way::Short, Way::Long] {
        terrain::draw(buf, size, &patches, way);
        meshes::draw(buf, size, &meshes, way);
        // Water that is nearer than what is seen the long way is there already.
        if way == Way::Short && water.is_finite() {
            view.draw_water(buf, size[0] as usize, water);
        }
    }
}

/// Turn the glyphs of materials around where the world is seen upside down. Cells with meshes
/// show their samples, which are upside down already.
pub(super) fn flip_glyphs(cells: &mut [AnsiCell], width: usize, samples: &SampleBuffer) {
    let stride = samples.width as usize;
    for (i, cell) in cells.iter_mut().enumerate() {
        let first = 2 + 2 * (i % width) + (2 + 2 * (i / width)) * stride;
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
fn arc(key: f32) -> f64 {
    (NEAREST - key as f64) / DEPTH_PER_RADIAN
}

/// Whether the light has crossed that from the opposite side of the world.
fn is_upside_down(key: f32) -> bool {
    let arc = arc(key);
    arc > 0.5 * PI && arc < 1.5 * PI
}

fn from_fn<const N: usize>(f: impl FnMut(usize) -> f64) -> [f64; N] {
    std::array::from_fn(f)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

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
        let ahead = view.see_position([5.0, 15.0, 55.0]).unwrap();
        let behind = view.see_position([5.0, -45.0, 55.0]).unwrap();
        assert_eq!((ahead.way, behind.way), (Way::Short, Way::Long));
        // The camera is a little behind the player.
        assert!((ahead.dist - 23.0).abs() < 0.2, "{}", ahead.dist);
        let around = 2.0 * std::f32::consts::PI * 60.0;
        assert!(
            (behind.dist - (around - 37.0)).abs() < 0.2,
            "{}",
            behind.dist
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
            if view.is_outside(ends, 2) {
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
