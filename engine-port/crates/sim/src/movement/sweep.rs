//! Moving a sphere with radius 1 until it hits something. Port of the `CheckCollision`
//! functions in C++ `server/mp_step.cpp`.

use super::soup::{Soup, Triangle};

type Vec3 = [f32; 3];

const EPSILON: f32 = 1e-6;
/// More than what rounding leaves of a motion along a surface.
const MIN_PUSH: f32 = 1e-5;

/// The first contact of a moving sphere.
pub(super) struct Hit {
    /// Part of the motion before the contact, from 0 to 1.
    pub time: f32,
    pub contact: Vec3,
    pub material: i32,
}

/// What a sphere at `pos` hits first when it moves by `motion`. If it `may_slide`, that is not
/// what it touches already and does not push against.
pub(super) fn first_hit(soup: &Soup, pos: &Vec3, motion: &Vec3, may_slide: bool) -> Option<Hit> {
    let swept = Swept::new(pos, motion);
    let mut first: Option<Hit> = None;
    let mut keep_first = |triangle: &Triangle, time: f32, contact: Vec3| {
        if may_slide && time == 0.0 && dot(motion, &sub(pos, &contact)) > -MIN_PUSH {
            return;
        }
        if time >= 0.0 && first.as_ref().map_or(time < 2.0, |f| time < f.time) {
            first = Some(Hit {
                time,
                contact,
                material: triangle.material,
            });
        }
    };

    let near = || soup.triangles.iter().filter(|t| swept.touches(t));
    for triangle in near() {
        let Some((time, contact)) = hit_triangle(triangle, pos, motion) else {
            continue;
        };
        let offset: Vec3 = std::array::from_fn(|i| pos[i] + motion[i] * time - contact[i]);
        // Not where the sphere was already inside.
        if (dot(&offset, &offset) - 1.0).abs() <= 0.001 {
            keep_first(triangle, time, contact);
        }
    }
    for triangle in near().filter(|t| t.is_box()) {
        if let Some((time, contact)) = hit_box(&triangle.min, &triangle.max, pos, motion) {
            keep_first(triangle, time, contact);
        }
    }
    first
}

/// Bounds of everything a moving sphere touches.
struct Swept {
    min: Vec3,
    max: Vec3,
}

impl Swept {
    fn new(pos: &Vec3, motion: &Vec3) -> Self {
        Self {
            min: std::array::from_fn(|i| pos[i].min(pos[i] + motion[i]) - 1.0),
            max: std::array::from_fn(|i| pos[i].max(pos[i] + motion[i]) + 1.0),
        }
    }

    fn touches(&self, triangle: &Triangle) -> bool {
        (0..3).all(|i| self.max[i] >= triangle.min[i] && self.min[i] <= triangle.max[i])
    }
}

/// Time and place of the contact with a triangle, from either side.
fn hit_triangle(triangle: &Triangle, pos: &Vec3, motion: &Vec3) -> Option<(f32, Vec3)> {
    let Triangle { tri, plane, .. } = triangle;
    let [nx, ny, nz, _] = *plane;
    let up = [nx, ny, nz];
    // Turn the plane against the motion.
    let side = if -dot(motion, &up) <= 0.0 { -1.0 } else { 1.0 };
    let normal = up.map(|n| n * side);
    let approach = -dot(motion, &normal);
    if approach.is_nan() || approach <= 0.0 {
        return None;
    }

    let nearest = sub(pos, &normal);
    let distance = dot(&nearest, &normal) + plane[3] * side;
    let time = if distance > 0.0 {
        distance / approach
    } else if distance > -1.0 {
        0.0
    } else {
        return None;
    };
    let contact: Vec3 = std::array::from_fn(|i| nearest[i] + time * motion[i]);

    let edges = [
        sub(&tri[1], &tri[0]),
        sub(&tri[2], &tri[1]),
        sub(&tri[0], &tri[2]),
    ];
    let is_inside = (0..3).all(|i| {
        let across = cross(&edges[i], &sub(&contact, &tri[i]));
        dot(&across, &up) * side >= 0.0
    });
    if is_inside {
        return (time <= 1.0).then_some((time, contact));
    }

    let mut first = None;
    let mut first_time = 2.0;
    let a = dot(motion, motion);
    for corner in tri {
        let offset = sub(pos, corner);
        let b = 2.0 * dot(&offset, motion);
        let c = dot(&offset, &offset) - 1.0;
        if let Some(time) = first_root(a, b, c)
            && time < first_time
        {
            first_time = time;
            first = Some(*corner);
        }
    }
    for (corner, edge) in tri.iter().zip(&edges) {
        let length = dot(edge, edge);
        if !(length.is_finite() && length > EPSILON) {
            continue;
        }
        let offset = sub(pos, corner);
        // The parts of the offset and of the motion across the edge.
        let along = dot(edge, &offset);
        let u: Vec3 = std::array::from_fn(|i| offset[i] * length - edge[i] * along);
        let along = dot(edge, motion);
        let v: Vec3 = std::array::from_fn(|i| motion[i] * length - edge[i] * along);
        let b = 2.0 * dot(&u, &v);
        let c = dot(&u, &u) - length * length;
        let Some(time) = first_root(dot(&v, &v), b, c).filter(|time| *time < first_time) else {
            continue;
        };
        let at: Vec3 = std::array::from_fn(|i| pos[i] + time * motion[i] - corner[i]);
        let along = dot(&at, edge);
        if (0.0..=length).contains(&along) {
            let part = along / length;
            first_time = time;
            first = Some(std::array::from_fn(|i| corner[i] + edge[i] * part));
        }
    }
    first.map(|contact| (first_time, contact))
}

/// The smaller solution of `a t² + b t + c = 0` if it is from 0 to 1.
fn first_root(a: f32, b: f32, c: f32) -> Option<f32> {
    let d = b * b - 4.0 * a * c;
    if !(a.is_finite() && a > EPSILON && d.is_finite() && d >= 0.0) {
        return None;
    }
    let root = (-b - d.sqrt()) / (2.0 * a);
    (0.0..=1.0).contains(&root).then_some(root)
}

/// Time and place of the contact with a box, whose edges and corners count as sharp.
fn hit_box(min: &Vec3, max: &Vec3, pos: &Vec3, motion: &Vec3) -> Option<(f32, Vec3)> {
    let bounds = |axis: usize| (min[axis] - 1.0, max[axis] + 1.0);
    let mut enter = -3.4e38f32;
    let mut exit = 3.4e38f32;
    let mut axis = 0;
    let mut normal = 0.0;

    for i in 0..3 {
        let (low, high) = bounds(i);
        if motion[i].abs() <= EPSILON {
            if pos[i] < low || pos[i] > high {
                return None;
            }
            continue;
        }
        let t_low = (low - pos[i]) / motion[i];
        let t_high = (high - pos[i]) / motion[i];
        let mut n = if motion[i] > 0.0 { -1.0 } else { 1.0 };
        let (first, last) = if t_low > t_high {
            n = -n;
            (t_high, t_low)
        } else {
            (t_low, t_high)
        };
        if first > enter {
            enter = first;
            axis = i;
            normal = n;
        }
        exit = exit.min(last);
        if enter > exit {
            return None;
        }
    }
    if exit < 0.0 || enter > 1.0 {
        return None;
    }

    if enter < 0.0 {
        // Already inside: leave by the nearest side.
        let mut depth = 3.4e38;
        for (i, p) in pos.iter().enumerate() {
            let (low, high) = bounds(i);
            for (distance, n) in [((p - low).abs(), -1.0), ((high - p).abs(), 1.0)] {
                if distance < depth {
                    (depth, axis, normal) = (distance, i, n);
                }
            }
        }
        enter = 0.0;
    }

    let mut contact: Vec3 = std::array::from_fn(|i| pos[i] + motion[i] * enter);
    contact[axis] -= normal;
    Some((enter, contact))
}

pub(super) fn dot(a: &Vec3, b: &Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: &Vec3, b: &Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
