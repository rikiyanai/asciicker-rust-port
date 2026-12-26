//! How the body and the legs of a creature follow its place and heading, which the server
//! decides. Ported from `BugRig.gd` of the Y92 repository.
//!
//! Every foot is a place in the world. One that stands does not move while the body goes over it.
//! When the body has carried the hip too far, the foot swings to a place ahead of the hip. Of a
//! long body the part ahead of the rider steers, and every segment behind is dragged along the
//! trail of the one before it.
//!
//! Lengths are in the measure of the [`Figure`](asciicker_sim::creatures::Figure): `x` is east,
//! `y` is up and `z` is south.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use asciicker_sim::creatures::{BodyPlan, Creature, Figure};
use asciicker_sim::movement::HEIGHT_SCALE;
use bevy::prelude::*;

/// Radians between neighbouring segments.
const MAX_BEND: f32 = 0.5;
/// The part of a stride that a foot is in the air.
const SWING_SHARE: f32 = 0.38;
/// Seconds. Creatures are faster here than in Y92, where the least is 0.05.
const SWING: [f32; 2] = [0.033, 0.15];
/// Whoever goes farther in one frame has been put there, in world units.
const TELEPORT: f32 = 30.0;
/// The most of the feet that are in the air at once.
const MOST_LIFTED: f32 = 0.5;
/// The most of a swing that its first frame covers.
const FIRST_LIFT: f32 = 0.6;
/// A foot this many times as far away as the leg is long is put down where it belongs.
const LOST: f32 = 1.3;
const WADE_DEPTH: f32 = 0.25;
/// Seconds for which the body keeps a pose at least. A smooth ripple would make the characters of
/// the outline flicker.
const POSE_HOLD: f32 = 0.1;
const POSE_STEP: f32 = 0.22;
/// Feet of a spider are this many times as far out as the hips.
const FOOT_SPREAD: f32 = 2.6;

/// What the legs of an actor do. Only those of creatures are used.
#[derive(Component, Default)]
pub struct Rig {
    pub mood: Mood,
    walk: Option<Walk>,
    pose: Option<Arc<Pose>>,
}

/// What a wild creature shows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mood {
    pub is_wild: bool,
    /// How far forward and up the front feet reach.
    pub lunge: [f32; 2],
}

struct Walk {
    creature: &'static Creature,
    at: Vec3,
    yaw: f32,
    speed: f32,
    turn: f32,
    travelled: f32,
    time: f32,
    /// The way of the pose that is shown, and since when.
    held: f32,
    held_at: f32,
    trail: Vec<Vec3>,
    tilt: Vec3,
    feet: Vec<Foot>,
}

struct Foot {
    pos: Vec3,
    from: Vec3,
    to: Vec3,
    /// How far it has swung, 1 while it stands.
    swing: f32,
}

/// What a creature looks like in this frame.
#[derive(Debug, Clone)]
pub struct Pose {
    pub creature: &'static Creature,
    /// Seconds since it came.
    pub time: f32,
    /// From head to tail.
    pub segments: Vec<Segment>,
    pub legs: Vec<Leg>,
    pub saddle: Vec3,
    pub is_wild: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Segment {
    pub pos: Vec3,
    /// Towards the head.
    pub ahead: Vec3,
    pub up: Vec3,
    /// Across, up and along.
    pub radii: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub struct Leg {
    pub hip: Vec3,
    pub knee: Vec3,
    pub foot: Vec3,
    pub is_standing: bool,
    pub segment: usize,
}

/// Where a leg hangs and where its foot wants to stand.
struct Place {
    hip: Vec3,
    home: Vec3,
    /// Legs of a beetle that step together. Else that of the segment.
    group: usize,
    side: f32,
    segment: usize,
}

fn forward(yaw: f32) -> Vec3 {
    Vec3::new(yaw.sin(), 0.0, yaw.cos())
}

/// To the left of a direction.
pub fn side_of(direction: Vec3) -> Vec3 {
    Vec3::new(direction.z, 0.0, -direction.x)
}

fn heading(direction: Vec3) -> f32 {
    direction.x.atan2(direction.z)
}

fn flat(direction: Vec3) -> Vec3 {
    direction.with_y(0.0).normalize_or_zero()
}

/// The short way from one angle to the other.
fn turn(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// The place in the world, with a raw height, of a point of a figure.
pub fn to_world(figure: &Figure, point: Vec3) -> [f32; 3] {
    let point = point * figure.size;
    [point.x, -point.z, point.y * HEIGHT_SCALE]
}

/// The ground and the water, as raw heights.
pub struct Land<'a> {
    pub ground: &'a dyn Fn([f32; 2]) -> Option<f32>,
    pub water: f32,
}

impl Rig {
    /// What to draw, if it is the rig of a creature.
    pub fn pose(&self) -> Option<&Arc<Pose>> {
        self.pose.as_ref()
    }

    /// Follows the creature to `pos`, which has a raw height, and to `facing` in degrees.
    pub fn follow(
        &mut self,
        creature: &'static Creature,
        pos: [f32; 3],
        facing: f32,
        dt: f32,
        land: &Land,
    ) -> Arc<Pose> {
        let figure = &creature.figure;
        let raw = HEIGHT_SCALE * figure.size;
        let at = Vec3::new(pos[0] / figure.size, pos[2] / raw, -pos[1] / figure.size);
        let yaw = facing.to_radians();
        let ground = |x: f32, z: f32| (land.ground)([x * figure.size, -z * figure.size]);
        // The terrain below a block or a bridge says nothing of what is below the feet.
        let is_on_ground = ground(at.x, at.z).is_some_and(|z| (z / raw - at.y).abs() <= 0.3);
        let height = |x: f32, z: f32| {
            let ground = ground(x, z).filter(|_| is_on_ground);
            ground
                .map_or(at.y, |z| z / raw)
                .max(land.water / raw - WADE_DEPTH)
        };

        let is_same = |walk: &&mut Walk| {
            std::ptr::eq(walk.creature, creature) && walk.at.distance(at) <= TELEPORT / figure.size
        };
        let is_fresh = self.walk.as_mut().filter(is_same).is_none();
        if is_fresh {
            self.walk = None;
        }
        let walk = self.walk.get_or_insert_with(|| Walk {
            creature,
            at,
            yaw,
            speed: 0.0,
            turn: 0.0,
            travelled: 0.0,
            time: 0.0,
            held: 0.0,
            held_at: 0.0,
            trail: Vec::new(),
            tilt: Vec3::ZERO,
            feet: Vec::new(),
        });
        let moved = (at - walk.at).with_y(0.0);
        walk.time += dt;
        walk.travelled += moved.length();
        if dt > 0.0 {
            let ease = 1.0 - (-dt * 12.0).exp();
            walk.speed = walk.speed.lerp(moved.length() / dt, ease);
            walk.turn = walk.turn.lerp(turn(walk.yaw, yaw) / dt, ease);
        }
        (walk.at, walk.yaw) = (at, yaw);
        let segments = walk.solve_spine(dt, is_fresh, &height);
        let lunge = self.mood.lunge;
        let legs = walk.solve_legs(&segments, moved, lunge, dt, is_fresh, &height);
        let seat = segments[figure.seat];
        let pose = Arc::new(Pose {
            creature,
            time: walk.time,
            saddle: seat.pos + seat.up * figure.saddle - seat.ahead * figure.saddle_behind,
            is_wild: self.mood.is_wild,
            segments,
            legs,
        });
        self.pose.insert(pose).clone()
    }
}

impl Walk {
    fn solve_spine(
        &mut self,
        dt: f32,
        is_fresh: bool,
        height: &dyn Fn(f32, f32) -> f32,
    ) -> Vec<Segment> {
        let figure = &self.creature.figure;
        let Figure {
            segments: count,
            seat,
            spacing,
            ..
        } = *figure;
        let (at, yaw) = (self.at, self.yaw);
        if is_fresh {
            let place = |i: usize| at + forward(yaw) * spacing * (seat as f32 - i as f32);
            self.trail = (0..count).map(place).collect();
        }
        let trail = &mut self.trail;
        let old: Vec<f32> = trail.iter().map(|point| point.y).collect();
        trail[seat] = at;
        // Ahead of the rider it leans into the turn, more towards the head.
        let lean = (self.turn * 0.1).clamp(-0.22, 0.22);
        for i in (0..seat).rev() {
            let yaw = yaw + lean * (seat - i) as f32;
            trail[i] = trail[i + 1] + forward(yaw) * spacing;
        }
        for i in seat + 1..count {
            let ahead = trail[i - 1];
            let pull = (ahead - trail[i]).with_y(0.0);
            let lead = if i == seat + 1 {
                yaw
            } else {
                heading(trail[i - 2] - ahead)
            };
            let is_pulled = pull.length_squared() > 0.0001;
            let bend = if is_pulled {
                turn(lead, heading(pull))
            } else {
                0.0
            };
            trail[i] = ahead - forward(lead + bend.clamp(-MAX_BEND, MAX_BEND)) * spacing;
        }

        let settle = if is_fresh {
            1.0
        } else {
            1.0 - (-dt * 16.0).exp()
        };
        let has_waited = self.time - self.held_at >= POSE_HOLD;
        if is_fresh || has_waited && (self.travelled - self.held).abs() >= POSE_STEP {
            self.held = (self.travelled / POSE_STEP).round() * POSE_STEP;
            self.held_at = self.time;
        }
        let breath = 0.03 * (self.time * 2.4).sin().round();
        let is_long = count > 1;
        let [across, up, along] = figure.radii;
        let mut places = Vec::new();
        for i in 0..count {
            let target = height(trail[i].x, trail[i].z);
            trail[i].y = old[i].lerp(target, settle);
            // A small ripple runs back along the body as it walks.
            let ripple = if is_long {
                0.05 * (1.4 * (self.held * 3.6 + i as f32 * 0.9).sin()).round()
            } else {
                0.06 * (self.held * PI / 1.1).sin().abs().round()
            };
            places.push(trail[i] + Vec3::Y * (figure.body_height + ripple + breath));
        }
        if !is_long {
            // The hull tilts with the ground under its ends.
            let ahead = forward(yaw);
            let [front, back] = [at + ahead, at - ahead].map(|end| height(end.x, end.z));
            let tilt = ahead * 2.0 + Vec3::Y * (front - back).clamp(-1.6, 1.6);
            self.tilt = self.tilt.lerp(tilt, settle);
        }
        (0..count)
            .map(|i| {
                let ahead = if is_long {
                    places[i.saturating_sub(1)] - places[(i + 1).min(count - 1)]
                } else {
                    self.tilt
                }
                .normalize_or_zero();
                let k = i as f32 / count.saturating_sub(1).max(1) as f32;
                let taper = match i {
                    0 if is_long => 0.86,
                    _ => 1.0 - 0.45 * ((k - 0.6) / 0.4).max(0.0),
                };
                Segment {
                    pos: places[i],
                    ahead,
                    up: ahead
                        .cross(side_of(ahead).normalize_or_zero())
                        .normalize_or_zero(),
                    radii: Vec3::new(across * taper, up * taper, along),
                }
            })
            .collect()
    }

    fn places(&self, segments: &[Segment]) -> Vec<Place> {
        let figure = &self.creature.figure;
        if !figure.legs.is_empty() {
            let body = segments[0];
            let ahead = flat(body.ahead);
            let across = side_of(ahead);
            let place = |&(side, hip, x, z, group): &(f32, f32, f32, f32, usize)| {
                let (out, below) = match figure.body {
                    BodyPlan::Spider => (x / FOOT_SPREAD, 0.0),
                    _ => (0.76, 0.22),
                };
                Place {
                    hip: body.pos + body.ahead * hip + across * side * out - body.up * below,
                    home: body.pos + ahead * z + across * side * x,
                    group,
                    side,
                    segment: 0,
                }
            };
            return figure.legs.iter().map(place).collect();
        }
        let mut places = Vec::new();
        for (i, segment) in segments.iter().enumerate().skip(1) {
            let ahead = flat(segment.ahead);
            let across = side_of(ahead);
            let width = segment.radii.x;
            // The front ones reach forward and the last ones back.
            let fan = (figure.seat as f32 - i as f32) / figure.seat.max(1) as f32 * 0.55 + 0.12;
            let reach = figure.reach * (0.55 + 0.45 * width / figure.radii[0]);
            places.extend([-1.0, 1.0].map(|side| Place {
                hip: segment.pos + across * side * width * 0.8 - segment.up * 0.08,
                home: segment.pos + ahead * fan + across * side * reach,
                group: i,
                side,
                segment: i,
            }));
        }
        places
    }

    fn solve_legs(
        &mut self,
        segments: &[Segment],
        moved: Vec3,
        lunge: [f32; 2],
        dt: f32,
        is_fresh: bool,
        height: &dyn Fn(f32, f32) -> f32,
    ) -> Vec<Leg> {
        let figure = &self.creature.figure;
        let places = self.places(segments);
        let on_ground = |point: Vec3| point.with_y(height(point.x, point.z));
        let has_groups = !figure.legs.is_empty();
        let speed = self.speed;
        let is_walking = speed > 0.15;
        let [least, most] = figure.stride;
        let stride = (least + speed * 0.075).clamp(least, most);
        let swing_time = (stride / speed.max(0.01) * SWING_SHARE).clamp(SWING[0], SWING[1]);
        let way = moved.normalize_or_zero();
        if is_fresh {
            let foot = |place: &Place| {
                // Spread over the stride, so that they never all step at once.
                let lag = if has_groups {
                    0.25 - 0.5 * place.group as f32
                } else {
                    let other = if place.side > 0.0 { 0.5 } else { 0.0 };
                    (place.group as f32 * 0.22 + other).fract() - 0.5
                };
                let ahead = flat(segments[place.segment].ahead);
                let pos = on_ground(place.home + ahead * lag * stride);
                Foot {
                    pos,
                    from: pos,
                    to: pos,
                    swing: 1.0,
                }
            };
            self.feet = places.iter().map(foot).collect();
        }

        let feet = &mut self.feet;
        let count = places.len();
        let length = figure.upper_leg + figure.lower_leg;
        let mut lifted = feet.iter().filter(|foot| foot.swing < 1.0).count();
        let mut legs = Vec::with_capacity(count);
        let front = figure.legs.iter().map(|leg| leg.3).fold(f32::MIN, f32::max);
        for (n, place) in places.iter().enumerate() {
            let Place { hip, home, .. } = *place;
            if hip.distance(feet[n].pos) > length * LOST {
                let ahead = if is_walking {
                    way * stride * 0.5
                } else {
                    Vec3::ZERO
                };
                let pos = on_ground(home + ahead);
                if feet[n].swing < 1.0 {
                    lifted -= 1;
                }
                feet[n] = Foot {
                    pos,
                    from: pos,
                    to: pos,
                    swing: 1.0,
                };
            }
            if feet[n].swing >= 1.0 {
                let gap = (home - feet[n].pos).with_y(0.0).length();
                let is_stretched = hip.distance(feet[n].pos) > length * 0.97;
                let trigger = if is_walking { stride * 0.5 } else { 0.42 };
                let stands = |i: usize| feet[i].swing >= 1.0;
                let is_free = if has_groups {
                    (0..count).all(|i| places[i].group == place.group || stands(i))
                } else {
                    n < 2 || n + 2 >= count || stands(n - 2) || stands(n + 2)
                };
                let wants = gap > trigger || is_stretched;
                let is_urgent = is_stretched || gap > trigger * 1.7;
                // Most feet carry the body, whatever the others want.
                let may = (lifted as f32) < count as f32 * MOST_LIFTED;
                if wants && may && (is_free || is_urgent) {
                    for (i, foot) in feet.iter_mut().enumerate() {
                        let is_with = has_groups && is_walking && places[i].group == place.group;
                        if foot.swing >= 1.0 && (i == n || is_with) {
                            foot.from = foot.pos;
                            foot.swing = 0.0;
                            lifted += 1;
                        }
                    }
                }
            }
            let foot = &mut feet[n];
            if foot.swing < 1.0 {
                let before = foot.swing;
                // However slow the frames are, a step shows the foot in the air once.
                let most = if before == 0.0 { FIRST_LIFT } else { 1.0 };
                foot.swing = (before + dt / swing_time).min(most);
                // It aims ahead of the moving hip until it is about to land.
                if before < 0.7 {
                    let rest = stride * 0.5 + speed * swing_time * (1.0 - foot.swing);
                    let ahead = if is_walking { way * rest } else { Vec3::ZERO };
                    foot.to = on_ground(home + ahead);
                }
                foot.pos = if foot.swing >= 1.0 {
                    foot.to
                } else {
                    let t = foot.swing;
                    let lift = (PI * t).sin() * figure.step_height;
                    foot.from.lerp(foot.to, t * t * (3.0 - 2.0 * t)) + Vec3::Y * lift
                };
            }
            let ahead = segments[place.segment].ahead;
            let is_front = figure.legs.get(n).is_some_and(|leg| leg.3 == front);
            let is_striking = is_front && lunge != [0.0; 2];
            let reach = if is_striking {
                flat(ahead) * lunge[0] + Vec3::Y * lunge[1]
            } else {
                Vec3::ZERO
            };
            let end = foot.pos + reach;
            let outward = side_of(ahead).normalize_or_zero() * place.side;
            let pole = Vec3::Y + outward * figure.knee_out + flat(ahead) * figure.knee_ahead;
            let pole = pole.normalize_or_zero();
            legs.push(Leg {
                hip,
                knee: knee(hip, end, [figure.upper_leg, figure.lower_leg], pole),
                foot: end,
                is_standing: foot.swing >= 1.0 && !is_striking,
                segment: place.segment,
            });
        }
        legs
    }
}

/// The joint of a leg that bends towards `pole`. A foot out of reach makes the leg straight.
fn knee(hip: Vec3, foot: Vec3, [upper, lower]: [f32; 2], pole: Vec3) -> Vec3 {
    let line = foot - hip;
    let distance = line.length();
    if distance < 0.001 {
        return hip + pole * upper;
    }
    let unit = line / distance;
    if distance >= upper + lower {
        return hip + line * (upper / (upper + lower));
    }
    let along = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let out = upper * upper - along * along;
    if out <= 0.0 {
        return hip + unit * along.clamp(0.0, upper);
    }
    let bend = pole - unit * pole.dot(unit);
    let bend = if bend.length_squared() < 0.0001 {
        Vec3::Y
    } else {
        bend.normalize()
    };
    hip + unit * along + bend * out.sqrt()
}

#[cfg(test)]
mod tests {
    use asciicker_sim::creatures::{CREATURES, STRIKE_TICKS, lunge};

    use super::*;

    const LAND: Land = Land {
        ground: &|_| Some(100.0),
        water: 55.0,
    };

    /// Runs for some frames with this speed and turn in units and degrees per second.
    fn run(
        rig: &mut Rig,
        creature: usize,
        [speed, turn]: [f32; 2],
        frames: usize,
    ) -> Vec<Arc<Pose>> {
        let dt = 1.0 / 60.0;
        let (mut pos, mut facing) = ([0.0, 0.0, 100.0f32], 0.0f32);
        let mut poses = Vec::new();
        for _ in 0..frames {
            facing += turn * dt;
            let (sin, cos) = facing.to_radians().sin_cos();
            pos[0] += sin * speed * dt;
            pos[1] -= cos * speed * dt;
            poses.push(rig.follow(&CREATURES[creature], pos, facing, dt, &LAND));
        }
        poses
    }

    #[test]
    fn feet_that_stand_stay_where_they_are() {
        for i in 0..CREATURES.len() {
            for speed in [0.0, 11.0, 40.0, 90.0] {
                let poses = run(&mut Rig::default(), i, [speed, 30.0], 240);
                let mut standing = 0;
                for pair in poses.windows(2) {
                    for (a, b) in pair[0].legs.iter().zip(&pair[1].legs) {
                        // The one who has been put down where it belongs has moved.
                        if a.is_standing && b.is_standing && speed <= 40.0 {
                            assert!(a.foot.distance(b.foot) < 1e-4, "{i} at {speed}");
                            standing += 1;
                        }
                    }
                }
                let figure = &CREATURES[i].figure;
                let ground = 100.0 / HEIGHT_SCALE / figure.size;
                let last = poses.last().unwrap();
                for leg in &last.legs {
                    let length = figure.upper_leg + figure.lower_leg;
                    assert!(leg.hip.distance(leg.foot) <= length * LOST + 1e-3);
                    assert!(!leg.is_standing || (leg.foot.y - ground).abs() < 1e-3);
                    let knee = leg.knee.distance(leg.hip);
                    assert!(knee <= figure.upper_leg * LOST + 1e-3, "{knee}");
                }
                assert!(standing > 0 || speed > 40.0);
            }
        }
    }

    #[test]
    fn they_step_when_they_walk() {
        for i in 0..CREATURES.len() {
            let steps = |speed: f32| {
                let poses = run(&mut Rig::default(), i, [speed, 0.0], 240);
                let lifts = poses.windows(2).map(|pair| {
                    let legs = pair[0].legs.iter().zip(&pair[1].legs);
                    legs.filter(|(a, b)| a.is_standing && !b.is_standing)
                        .count()
                });
                lifts.sum::<usize>()
            };
            assert_eq!(steps(0.0), 0);
            assert!(steps(11.0) > 10, "{}", steps(11.0));
            assert!(steps(40.0) > steps(11.0));
        }
    }

    #[test]
    fn a_long_body_follows_the_turn() {
        let long = CREATURES.iter().position(|c| c.figure.segments > 1);
        let poses = run(&mut Rig::default(), long.unwrap(), [40.0, 90.0], 60);
        let segments = &poses.last().unwrap().segments;
        let turns = segments.windows(2).map(|pair| {
            let [a, b] = [pair[0].ahead, pair[1].ahead].map(heading);
            turn(b, a)
        });
        let turns: Vec<f32> = turns.collect();
        assert!(turns.iter().sum::<f32>() > 0.3, "{turns:?}");
        assert!(turns.iter().all(|t| t.abs() <= MAX_BEND + 0.01));
    }

    #[test]
    fn a_spider_bites_with_its_front_legs() {
        let spider = CREATURES.iter().position(|c| c.wild.is_some()).unwrap();
        let mut rig = Rig::default();
        let mut feet = |lunge: [f32; 2]| {
            let is_wild = true;
            rig.mood = Mood { is_wild, lunge };
            let pose = run(&mut rig, spider, [0.0; 2], 1).pop().unwrap();
            assert!(pose.is_wild);
            pose.legs.iter().map(|leg| leg.foot).collect::<Vec<_>>()
        };
        let before = feet([0.0; 2]);
        for ticks in 0..STRIKE_TICKS.iter().sum() {
            let [forward, up] = lunge(ticks);
            let moved = feet([forward, up]).into_iter().zip(&before);
            for (n, (after, before)) in moved.enumerate() {
                // It faces south, and the first two are the front legs.
                let expected = if n < 2 {
                    Vec3::new(0.0, up, forward)
                } else {
                    Vec3::ZERO
                };
                assert!((after - before).distance(expected) < 1e-3, "{ticks}: {n}");
            }
        }
        assert_eq!(feet([0.0; 2]), before);
    }

    #[test]
    fn a_leap_starts_anew() {
        let mut rig = Rig::default();
        run(&mut rig, 0, [40.0, 0.0], 30);
        let far = rig.follow(&CREATURES[0], [900.0, 0.0, 100.0], 0.0, 0.1, &LAND);
        let body = far.segments[0].pos;
        assert!(far.legs.iter().all(|leg| leg.foot.distance(body) < 4.0));
        assert_eq!(far.time, 0.1);
        let saddle = to_world(&CREATURES[0].figure, far.saddle);
        assert!(
            (saddle[0] - 900.0).abs() < 0.01 && saddle[2] > 130.0,
            "{saddle:?}"
        );
    }
}
