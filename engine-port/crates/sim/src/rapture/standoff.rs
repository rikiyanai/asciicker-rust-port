//! Keeps the companion and hostile NPCs out of the beam. For the server.

use super::beam::{RING_HALF_HEIGHT, RING_HALF_WIDTH};

/// Screen cells per world unit on the ground, at the fixed zoom of the game.
pub const COLUMNS_PER_UNIT: f32 = 1.5;
pub const ROWS_PER_UNIT: f32 = 0.75;

/// Force of all walks in this module, the same as for following and chasing.
pub const FORCE: f32 = 0.5;

const COMPANION_MARGIN: f32 = 3.0;
const COMPANION_START: f32 = 1.5;
const COMPANION_STOP: f32 = 0.5;
const RETREAT_MARGIN: f32 = 6.0;

/// Radius around the body that the beam covers on the ground from any side, in world units.
pub fn footprint_radius() -> f32 {
    (RING_HALF_WIDTH / COLUMNS_PER_UNIT).max(RING_HALF_HEIGHT / ROWS_PER_UNIT)
}

pub fn companion_radius() -> f32 {
    footprint_radius() + COMPANION_MARGIN
}

pub fn retreat_radius() -> f32 {
    footprint_radius() + RETREAT_MARGIN
}

/// Whether an NPC may chase or hit this player. `death_tick` is 0 for the living.
pub fn may_target_player(active: bool, alive: bool, death_tick: u32, in_rapture: bool) -> bool {
    active && alive && death_tick == 0 && !in_rapture
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Walking to the goal; pass it back in the next tick.
    pub moving: bool,
    pub goal: [f32; 2],
    pub distance: f32,
    /// In world directions.
    pub force: [f32; 2],
}

/// Direction from the body to `at`; straight on the body, the side where a companion appears.
fn side(body: [f32; 2], at: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (at[0] - body[0], at[1] - body[1]);
    let d = (dx * dx + dy * dy).sqrt();
    if d < 0.01 {
        [-4.0 / 5.0, -3.0 / 5.0]
    } else {
        [dx / d, dy / d]
    }
}

/// The companion walks to the point `radius` from the body on its own side and stays there.
pub fn companion_step(body: [f32; 2], at: [f32; 2], radius: f32, was_moving: bool) -> Step {
    let side = side(body, at);
    let goal = [body[0] + side[0] * radius, body[1] + side[1] * radius];
    let (gx, gy) = (goal[0] - at[0], goal[1] - at[1]);
    let distance = (gx * gx + gy * gy).sqrt();
    let moving = if was_moving {
        distance >= COMPANION_STOP
    } else {
        distance > COMPANION_START
    };
    Step {
        moving,
        goal,
        distance,
        force: if moving && distance > 0.01 {
            [gx / distance * FORCE, gy / distance * FORCE]
        } else {
            [0.0; 2]
        },
    }
}

/// The force with which a hostile NPC within `radius` backs away from the body.
pub fn retreat_force(body: [f32; 2], at: [f32; 2], radius: f32) -> Option<[f32; 2]> {
    let (dx, dy) = (at[0] - body[0], at[1] - body[1]);
    if dx * dx + dy * dy >= radius * radius {
        return None;
    }
    Some(side(body, at).map(|s| s * FORCE))
}

/// Yaw in degrees of an actor facing a world direction.
pub fn facing_degrees(dx: f32, dy: f32) -> f32 {
    f64::from(dy).atan2(f64::from(dx)).to_degrees() as f32 + 90.0
}

/// Yaw and yaw-relative force that make the movement step walk along a world force.
pub fn walk_along(world_force: [f32; 2]) -> ([f32; 2], f32) {
    let yaw = facing_degrees(world_force[0], world_force[1]);
    let (s, c) = ((f64::from(yaw) * (std::f64::consts::PI / 180.0)) as f32).sin_cos();
    let [x, y] = world_force;
    ([x * c + y * s, -x * s + y * c], yaw)
}
