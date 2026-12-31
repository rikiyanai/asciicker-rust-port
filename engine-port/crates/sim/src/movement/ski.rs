//! Gliding on skis. `server/mp_ski.h` of the CP437 game has the same formulas and numbers, and both
//! are tested with the steps in `tests/golden/ski_steps.txt`.
//!
//! Skis run along their heading and hardly to the side. Steering turns the heading, the ground pulls
//! them down its slope, and pulling back brakes.

use super::facing::{facing_towards, world_direction, wrap_degrees};
use super::{HEIGHT_SCALE, MoveInput, MoveState, STEP_FRAMES, XY_SPEED};

/// All speeds are those of characters and all times are 60 Hz frames.
const GRAVITY: f32 = 1.0;
/// Pushing gets weaker with speed and does nothing from this on.
const PUSH_SPEED: f32 = 16.5;
const PUSH: f32 = 1.25;
const BRAKE: f32 = 0.95;
const MAX_SPEED: f32 = 27.0;
/// What the snow leaves of the speed along the skis and to their side.
const GLIDE: f32 = 0.995;
const GRIP: f32 = 0.84;
/// The share of the speed lost to the side that a turn keeps.
const CARVE: f32 = 0.5;
const FRICTION: f32 = 0.012;
/// Skis at rest stay there if the slope pulls no harder.
const HOLD: f32 = 0.08;
const STILL: f32 = 0.5;
/// Slower than this skis step round.
const SLOW: f32 = 1.5;
/// Degrees per frame.
const STEP_ROUND: f32 = 15.0;
const TURN: f32 = 10.0;
const TURN_LOST_PER_SPEED: f32 = 0.35;
const LEAST_TURN: f32 = 3.0;
/// Cosine from the heading: pulling further back than this brakes, further ahead pushes.
const BACK: f32 = -0.5;
const AHEAD: f32 = 0.5;
/// Steeper ground counts as this steep.
const STEEPEST: f32 = 1.5;
/// So far to each side the height of the ground is looked up, in world units.
pub(super) const REACH: f32 = 1.0;
/// Raw height from the ground up to which skis are on it. On a slope the middle of the body is
/// higher above the ground than its lowest point.
pub(super) const HOVER: f32 = 12.0;

/// What skis are doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Along the axes of the world.
    pub vel: [f32; 2],
    /// Degrees: 0 = south, 90 = east.
    pub facing: f32,
    /// Whether the skier works with legs and poles.
    pub is_pushing: bool,
}

/// One step of `frames` frames on the ground. `wish` is where to, in the world, with a length up to
/// 1. `slope` is how much the ground rises along x and y, in world units for each.
pub fn glide(run: Run, wish: [f32; 2], slope: [f32; 2], frames: f32) -> Run {
    let strength = (wish[0] * wish[0] + wish[1] * wish[1]).sqrt().min(1.0);
    let has_wish = strength >= 0.01;

    let mut facing = run.facing;
    let ahead = direction(facing);
    let mut along = run.vel[0] * ahead[0] + run.vel[1] * ahead[1];
    let mut aligned = 0.0;
    if has_wish {
        let length = (wish[0] * wish[0] + wish[1] * wish[1]).sqrt();
        aligned = (wish[0] * ahead[0] + wish[1] * ahead[1]) / length;
    }
    let is_slow = along < SLOW;
    let is_braking = has_wish && aligned < BACK && !is_slow;
    if has_wish && !is_braking {
        let turn = wrap_degrees(facing_towards(wish[0], wish[1]) - facing);
        let most = if is_slow {
            STEP_ROUND
        } else {
            (TURN - TURN_LOST_PER_SPEED * along).max(LEAST_TURN)
        } * frames;
        facing = wrap_degrees(facing + turn.clamp(-most, most));
    }

    let ahead = direction(facing);
    let side = [-ahead[1], ahead[0]];
    along = run.vel[0] * ahead[0] + run.vel[1] * ahead[1];
    let across = run.vel[0] * side[0] + run.vel[1] * side[1];
    let kept = across * GRIP.powf(frames);
    if along > 0.0 && !is_braking {
        along += (across.abs() - kept.abs()) * CARVE;
    }

    let pull = pull(facing, slope);
    along += pull * frames;
    let push_speed = PUSH_SPEED * strength;
    let is_pushing = has_wish && !is_braking && aligned > AHEAD && along < push_speed;
    if is_pushing {
        let effort = (1.0 - along / push_speed).min(1.0);
        along += PUSH * strength * effort * frames;
    }
    if is_braking {
        along = (along - BRAKE * strength * frames).max(0.0);
    }

    along *= GLIDE.powf(frames);
    let friction = FRICTION * frames;
    along = if along > friction {
        along - friction
    } else if along < -friction {
        along + friction
    } else {
        0.0
    };
    if !has_wish && along.abs() < STILL && kept.abs() < STILL && pull.abs() <= HOLD {
        return Run {
            vel: [0.0; 2],
            facing,
            is_pushing: false,
        };
    }
    along = along.clamp(-MAX_SPEED, MAX_SPEED);
    Run {
        vel: [
            along * ahead[0] + kept * side[0],
            along * ahead[1] + kept * side[1],
        ],
        facing,
        is_pushing,
    }
}

/// How the slope speeds up skis that point to `facing`.
fn pull(facing: f32, slope: [f32; 2]) -> f32 {
    let ahead = direction(facing);
    let rise = slope[0] * ahead[0] + slope[1] * ahead[1];
    -GRAVITY * rise / (1.0 + rise * rise)
}

/// The slope at the feet, from the raw heights of the ground [`REACH`] west, east, south and north
/// of them. Where there is none, the ground at the feet counts.
pub(super) fn slope(feet: f32, around: [Option<f32>; 4]) -> [f32; 2] {
    let [west, east, south, north] = around.map(|height| height.unwrap_or(feet));
    let scale = 1.0 / (2.0 * REACH * HEIGHT_SCALE);
    let [x, y] = [(east - west) * scale, (north - south) * scale];
    let steepness = (x * x + y * y).sqrt();
    let ease = if steepness > STEEPEST {
        STEEPEST / steepness
    } else {
        1.0
    };
    [x * ease, y * ease]
}

/// Whether ground that is so much higher [`REACH`] away belongs to the same slope. Walls and
/// drops do not.
pub(super) fn is_slope(rise: f32) -> bool {
    rise.abs() <= STEEPEST * REACH * HEIGHT_SCALE
}

impl MoveState {
    /// Speed and facing of the next step on skis, along the ground. In the air nothing changes.
    /// Returns whether the skier moves or wants to.
    pub(super) fn glide(&mut self, input: &MoveInput) -> bool {
        let wish = world_direction([input.force[0], input.force[1]], self.yaw);
        let has_wish = wish[0] * wish[0] + wish[1] * wish[1] >= 0.0001;
        if !self.is_grounded() {
            self.walk = -1;
            return has_wish || self.vel[0] != 0.0 || self.vel[1] != 0.0;
        }
        let run = Run {
            vel: [self.vel[0], self.vel[1]],
            facing: self.facing,
            is_pushing: false,
        };
        let slope = self.snow.unwrap_or([0.0; 2]);
        let run = glide(run, wish, slope, STEP_FRAMES);
        self.facing = run.facing;
        self.vel[0] = run.vel[0];
        self.vel[1] = run.vel[1];
        if self.snow.is_some() {
            let rise = slope[0] * run.vel[0] + slope[1] * run.vel[1];
            self.vel[2] = rise * XY_SPEED * HEIGHT_SCALE;
        }
        if run.is_pushing {
            let speed = (run.vel[0] * run.vel[0] + run.vel[1] * run.vel[1]).sqrt();
            self.walk = self.walk.max(0);
            self.advance_walk(64.0 * speed);
        } else {
            self.walk = -1;
        }
        has_wish || run.vel != [0.0; 2]
    }

    /// Whether skis stand still and go on doing so.
    pub(super) fn is_held_by_snow(&self) -> bool {
        self.vel.iter().all(|v| v.abs() <= 0.01)
            && (self.snow).is_some_and(|slope| pull(self.facing, slope).abs() <= HOLD)
    }
}

/// The way that a facing points in the world.
fn direction(facing: f32) -> [f32; 2] {
    let (sin, cos) = facing.to_radians().sin_cos();
    [sin, -cos]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: [f32; 2] = [0.0; 2];
    const SOUTH: [f32; 2] = [0.0, -1.0];
    const NORTH: [f32; 2] = [0.0, 1.0];
    const EAST: [f32; 2] = [1.0, 0.0];
    const NONE: [f32; 2] = [0.0; 2];
    const FRAMES: f32 = 0.9;

    fn still() -> Run {
        Run {
            vel: [0.0; 2],
            facing: 0.0,
            is_pushing: false,
        }
    }

    fn after(mut run: Run, steps: usize, wish: [f32; 2], slope: [f32; 2]) -> Run {
        for _ in 0..steps {
            run = glide(run, wish, slope, FRAMES);
        }
        run
    }

    fn speed(run: Run) -> f32 {
        run.vel[0].hypot(run.vel[1])
    }

    #[test]
    fn pushing_starts_and_letting_go_glides_on() {
        let pushed = after(still(), 60, SOUTH, FLAT);
        assert!((14.5..=16.5).contains(&speed(pushed)), "{pushed:?}");
        assert!(pushed.vel[1] < 0.0 && pushed.vel[0].abs() < 0.01);
        let later = after(pushed, 30, NONE, FLAT);
        assert!(!later.is_pushing);
        assert!(speed(later) > 0.8 * speed(pushed), "momentum: {later:?}");
        let end = after(pushed, 600, NONE, FLAT);
        assert_eq!(end.vel, [0.0; 2], "and it ends");
    }

    #[test]
    fn braking_is_much_shorter_than_gliding_out_and_does_not_turn() {
        let pushed = after(still(), 60, SOUTH, FLAT);
        let braked = after(pushed, 10, NORTH, FLAT);
        assert!(speed(braked) < 0.5 * speed(after(pushed, 10, NONE, FLAT)));
        assert_eq!(braked.facing, pushed.facing);
        // Whoever goes on pulling turns round and sets off the other way.
        let back = after(pushed, 90, NORTH, FLAT);
        assert!(back.vel[1] > 5.0, "{back:?}");
    }

    #[test]
    fn slopes_pull_down_and_stop_those_who_go_up() {
        // The ground rises to the north; the skis point south.
        let hill = [0.0, 0.5];
        let down = after(still(), 200, NONE, hill);
        assert!(speed(down) > 10.0 && down.vel[1] < 0.0, "{down:?}");
        assert!(speed(after(down, 2000, SOUTH, [0.0, 1.0])) <= MAX_SPEED);
        let up = Run {
            vel: [0.0, 8.0],
            facing: 180.0,
            ..still()
        };
        assert!(speed(after(up, 20, NONE, hill)) < speed(after(up, 20, NONE, FLAT)));
        // Pushing gets up there, slowly.
        let climbing = after(up, 200, NORTH, hill);
        assert!((9.0..12.0).contains(&climbing.vel[1]), "{climbing:?}");
        // Hardly any slope holds.
        assert_eq!(after(still(), 100, NONE, [0.0, 0.05]).vel, [0.0; 2]);
        // So do skis across the slope.
        assert_eq!(after(still(), 100, NONE, [0.5, 0.0]).vel, [0.0; 2]);
    }

    #[test]
    fn steering_carves_and_is_wider_at_speed() {
        let steps_to_turn = |speed: f32| {
            let mut run = Run {
                vel: [0.0, -speed],
                ..still()
            };
            let steps = (1..200).find(|_| {
                run = glide(run, EAST, FLAT, FRAMES);
                (run.facing - 90.0).abs() < 1.0
            });
            steps.unwrap()
        };
        assert!(steps_to_turn(18.0) > steps_to_turn(4.0));
        let pushed = after(still(), 60, SOUTH, FLAT);
        let turned = after(pushed, 40, EAST, FLAT);
        assert!(
            turned.vel[0] > 5.0 && turned.vel[1].abs() < 0.5,
            "{turned:?}"
        );
    }

    #[test]
    fn steps_are_those_of_the_cp437_game() {
        let steps = include_str!("../../tests/golden/ski_steps.txt");
        for line in steps.lines() {
            let values: Vec<f32> = line.split(' ').map(|word| word.parse().unwrap()).collect();
            let [
                vx,
                vy,
                facing,
                wx,
                wy,
                sx,
                sy,
                to_x,
                to_y,
                to_facing,
                pushes,
            ] = values[..]
            else {
                panic!("{line}");
            };
            let run = Run {
                vel: [vx, vy],
                facing,
                is_pushing: false,
            };
            let run = glide(run, [wx, wy], [sx, sy], FRAMES);
            let is_near = |a: f32, b: f32| (a - b).abs() < 0.002;
            assert!(
                is_near(run.vel[0], to_x)
                    && is_near(run.vel[1], to_y)
                    && wrap_degrees(run.facing - to_facing).abs() < 0.005
                    && run.is_pushing == (pushes == 1.0),
                "{line}: {run:?}"
            );
        }
        assert_eq!(steps.lines().count(), 480);
    }

    #[test]
    fn slope_from_heights_and_ground_that_is_missing() {
        let around = [Some(92.0), Some(108.0), Some(100.0), None];
        assert_eq!(slope(100.0, around), [0.5, 0.0]);
        assert_eq!(slope(100.0, [None; 4]), [0.0, 0.0]);
        let steep = [Some(0.0), Some(200.0), None, None];
        assert_eq!(slope(100.0, steep), [STEEPEST, 0.0]);
    }
}
