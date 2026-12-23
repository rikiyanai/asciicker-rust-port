//! One 15 ms step of a walking, jumping, swimming or flying character.
//!
//! Port of C++ `Animate` (physics.cpp). As there, heights are raw map heights and
//! speeds are per 60 Hz frame. Only `PhysicsIO` has heights in world units.

use std::f32::consts::PI;

use super::collision::{CollisionResult, check_collision};
use super::constants::*;
use super::geometry::{Area, collect_terrain_triangles, collect_world_triangles};
use super::soup::Soup;
use super::{PhysicsIO, PhysicsState};
use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::audio::{StepOutcome, Surface};
use crate::render::assembly::MeshRegistry;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;

/// Deeper than this in body heights, steps sound of water.
const WET_FEET: f32 = 0.1;

/// What a character can bump into.
pub struct Surroundings<'a> {
    pub terrain: &'a RuntimeTerrain,
    pub world: &'a RuntimeWorld,
    pub meshes: &'a MeshRegistry,
}

/// Where a sweep ended.
struct Sweep {
    pos: [f32; 3],
    /// How level the most level surface was that the character touched, 0 for none.
    ground: f32,
    /// Top of everything around the character.
    max_height: f32,
    /// The surface of which most triangles were touched.
    surface: Option<Surface>,
}

/// Move the character by one step. `time_us` is the time at the end of the step. Returns
/// what is needed to make a sound of it.
pub fn step(
    state: &mut PhysicsState,
    io: &mut PhysicsIO,
    surroundings: &Surroundings,
    time_us: u64,
) -> StepOutcome {
    let scale = HEIGHT_SCALE as f32;
    let pos = [io.pos[0], io.pos[1], io.pos[2] * scale];
    let water = io.water * scale;

    turn(state, io);
    let depth = (water - pos[2]) / io.world_height;
    let walked = io.player_stp;
    let (is_moving, speed) = walk(state, io, depth);
    let mut outcome = StepOutcome {
        walked: [walked, io.player_stp],
        speed,
        depth: depth.clamp(0.0, 1.0),
        ..Default::default()
    };
    rise_or_sink(state, io, pos[2], water, time_us, is_moving);
    take_impulse(state, io);

    let sweep = sweep(state, io, pos, water, surroundings);
    state.vel = [
        (sweep.pos[0] - pos[0]) / (XY_SPEED * STEP_FRAMES),
        (sweep.pos[1] - pos[1]) / (XY_SPEED * STEP_FRAMES),
        (sweep.pos[2] - pos[2]) / STEP_FRAMES,
    ];
    let [vx, vy, vz] = state.vel;
    let climb = vz.max(0.0) / scale * 4.0;
    state.slope = climb.atan2(XY_SPEED * (vx * vx + vy * vy).sqrt());

    let is_resting = !is_moving
        && sweep.ground > 0.0
        && vx.abs() <= 0.1
        && vy.abs() <= 0.1
        && vz.abs() <= 0.1 * 16.0;
    if is_resting {
        // Do not creep down slopes.
        state.vel = [0.0; 3];
    } else {
        io.pos = [sweep.pos[0], sweep.pos[1], sweep.pos[2] / scale];
    }

    let contact = (state.accum_contact + sweep.ground.max(0.0)).min(GROUNDED_MAX_ACCUM);
    outcome.grounded = contact >= GROUNDED_THRESHOLD;
    outcome.landed = outcome.grounded && state.accum_contact < GROUNDED_THRESHOLD;
    state.accum_contact = contact;

    if outcome.depth > WET_FEET {
        state.surface = Surface::Water;
    } else if let Some(surface) = sweep.surface {
        state.surface = surface;
    }
    outcome.surface = state.surface;

    if io.jump && (state.accum_contact >= GROUNDED_THRESHOLD || io.is_bee) {
        state.accum_contact = 0.0;
        if !io.is_bee || io.pos[2] * scale < sweep.max_height + BEE_CEILING {
            state.vel[2] = state.vel[2].max(0.0) + JUMP_VELOCITY;
            outcome.jumped = true;
        }
        io.jump = false;
    }
    io.grounded = state.accum_contact >= GROUNDED_THRESHOLD;
    state.accum_contact *= GROUNDED_DECAY;
    state.vel[2] = state.vel[2].min(MAX_RISE);

    if io.is_bee {
        if !io.grounded {
            // The wings beat faster on the way up.
            advance_walk(io, 128.0 * state.vel[2].max(1.0));
        } else if io.x_force == 0.0 && io.y_force == 0.0 {
            io.player_stp = -1;
        }
    }
    outcome
}

fn turn(state: &mut PhysicsState, io: &mut PhysicsIO) {
    state.yaw_vel = (state.yaw_vel + STEP_FRAMES * io.torque).clamp(-MAX_YAW_VEL, MAX_YAW_VEL);
    if state.yaw_vel.abs() < 1.0 && io.torque == 0.0 {
        state.yaw_vel = 0.0;
    }
    io.yaw += STEP_FRAMES * 0.5 * state.yaw_vel;
    let damping = VEL_DAMPING.powf(STEP_FRAMES);
    state.yaw_vel *= damping * damping;
}

/// Accelerate along the force. `depth` is how far the character is under water, in body
/// heights. Returns whether there is a force, and the speed.
fn walk(state: &mut PhysicsState, io: &mut PhysicsIO, depth: f32) -> (bool, f32) {
    let force = (io.x_force * io.x_force + io.y_force * io.y_force).sqrt();
    let is_moving = force >= 0.01;
    if is_moving {
        let direction = [io.x_force / force, io.y_force / force];
        io.player_dir = turn_towards(io.player_dir, direction);
        let uphill = state.slope.cos();
        state.vel[0] += STEP_FRAMES * direction[0] * uphill;
        state.vel[1] += STEP_FRAMES * direction[1] * uphill;
    }

    let [vx, vy, _] = state.vel;
    let mut speed_squared = vx * vx + vy * vy;
    if speed_squared < 1.0 && !is_moving {
        state.vel[0] = 0.0;
        state.vel[1] = 0.0;
        if !io.is_bee {
            io.player_stp = -1;
        }
        return (false, 0.0);
    }

    // Without a force this stops the character at once.
    let force = if is_moving { force.min(1.0) } else { 0.0 };
    let limit = (MAX_SPEED_SQUARED - 17.0 * depth)
        .max(MAX_SPEED_SQUARED_WATER)
        .min(MAX_SPEED_SQUARED * (force * force * force));
    if speed_squared > limit {
        let slowdown = (limit / speed_squared).sqrt();
        speed_squared = limit;
        state.vel[0] *= slowdown;
        state.vel[1] *= slowdown;
    }
    let stride = if io.is_bee { 24.0 } else { 64.0 };
    let speed = speed_squared.sqrt();
    advance_walk(io, stride * speed);

    let damping = VEL_DAMPING.powf(STEP_FRAMES);
    state.vel[0] *= damping;
    state.vel[1] *= damping;
    (is_moving, speed)
}

/// Advance the counter that drives the walk animation.
fn advance_walk(io: &mut PhysicsIO, distance: f32) {
    io.player_stp = io.player_stp.max(0).wrapping_add(distance as i32) & i32::MAX;
}

/// Gravity, buoyancy and the drag of the water.
fn rise_or_sink(
    state: &mut PhysicsState,
    io: &PhysicsIO,
    z: f32,
    water: f32,
    time_us: u64,
    is_moving: bool,
) {
    // Bob on the waves.
    let wave = 2.0 * ((time_us >> 10) & 0x7FF) as f32 * PI / 2048.0;
    let amplitude = if is_moving { 0.1 } else { 0.05 };
    let center = BUOYANCY_CENTER + amplitude * wave.sin();
    let height = io.world_height;

    if io.fly {
        if io.z_force.abs() > 0.001 {
            state.vel[2] += STEP_FRAMES * io.z_force;
        }
        state.vel[2] *= VEL_DAMPING.powf(STEP_FRAMES);
    } else {
        let lift = (water - (z + center * height)) / (2.0 * center * height);
        state.vel[2] += STEP_FRAMES * lift.max(-center).min(1.0 - center);
    }

    let depth = ((water - z) / height).clamp(0.0, 1.0);
    let xy_drag = (1.0 - 0.5 * depth).powf(STEP_FRAMES);
    state.vel[0] *= xy_drag;
    state.vel[1] *= xy_drag;
    state.vel[2] *= if io.is_bee && state.vel[2] < 0.0 {
        VEL_DAMPING.powf(STEP_FRAMES)
    } else {
        (1.0 - 0.1 * depth).powf(STEP_FRAMES)
    };
}

fn take_impulse(state: &mut PhysicsState, io: &mut PhysicsIO) {
    state.vel[0] += io.x_impulse;
    state.vel[1] += io.y_impulse;
    if io.x_impulse.abs() + io.y_impulse.abs() > 1.0 && state.vel[2] > 0.0 {
        state.vel[2] = 0.0;
    }
    io.x_impulse *= IMPULSE_DRAIN;
    io.y_impulse *= IMPULSE_DRAIN;
}

/// Move by the current velocity, sliding along whatever is in the way. Asks for a jump
/// where a wall blocks the character.
fn sweep(
    state: &PhysicsState,
    io: &mut PhysicsIO,
    pos: [f32; 3],
    water: f32,
    surroundings: &Surroundings,
) -> Sweep {
    let mul_xy = 1.0 / io.world_radius;
    let mul_z = 2.0 / io.world_height;
    let area = Area::around_path(
        [pos[0], pos[1]],
        [STEP_FRAMES * state.vel[0], STEP_FRAMES * state.vel[1]],
        io.world_radius,
    );
    let mut soup = Soup::new(mul_xy, mul_z, water);
    collect_world_triangles(surroundings.world, surroundings.meshes, &area, &mut soup);
    collect_terrain_triangles(surroundings.terrain, &area, &mut soup);

    // From here on the character is a sphere with radius 1.
    let mut center = [
        pos[0] * mul_xy,
        pos[1] * mul_xy,
        (pos[2] + io.world_height * 0.5) * mul_z,
    ];
    let mut motion = [
        XY_SPEED * state.vel[0] * STEP_FRAMES * mul_xy,
        XY_SPEED * state.vel[1] * STEP_FRAMES * mul_xy,
        state.vel[2] * STEP_FRAMES * mul_z,
    ];
    let mut ground = 0.0f32;
    let mut touched = [0; Surface::ALL.len()];

    for _ in 0..MAX_SUBSTEPS {
        let is_still = motion[0].abs() <= XY_THRESH && motion[1].abs() <= XY_THRESH;
        if is_still && motion[2].abs() <= Z_THRESH {
            break;
        }

        let mut first = None;
        let mut first_time = 2.0;
        for item in &soup.items {
            if let CollisionResult::Hit { toi, contact } =
                check_collision(&item.tri, &item.nrm, &center, &motion)
                && toi < first_time
            {
                first_time = toi;
                first = Some((contact, item.surface));
            }
        }
        let Some((contact, surface)) = first else {
            center = std::array::from_fn(|i| center[i] + motion[i]);
            break;
        };

        let path = motion.map(|m| m * first_time);
        let normal: [f32; 3] = std::array::from_fn(|i| center[i] + path[i] - contact[i]);
        touched[surface as usize] += 1;
        // Stop just short of the surface.
        let length = (path[0] * path[0] + path[1] * path[1] + path[2] * path[2]).sqrt();
        let ratio = if length > SAFE_DISTANCE {
            (length - SAFE_DISTANCE) / length
        } else {
            0.0
        };
        center = std::array::from_fn(|i| center[i] + path[i] * ratio);

        if !io.fly && first_time < 0.2 && normal[2] < 0.8 {
            io.jump = true;
        }

        let remaining = (1.0 - first_time).min(0.99);
        motion = motion.map(|m| m * remaining);
        let into = motion[0] * normal[0] + motion[1] * normal[1] + motion[2] * normal[2];
        motion = std::array::from_fn(|i| motion[i] - normal[i] * into);
        ground = ground.max(normal[2]);
    }

    Sweep {
        pos: [
            center[0] / mul_xy,
            center[1] / mul_xy,
            center[2] / mul_z - io.world_height * 0.5,
        ],
        ground,
        max_height: soup.max_height,
        surface: most_common(touched),
    }
}

/// The surface touched most, of several the first one.
fn most_common(touched: [u32; Surface::ALL.len()]) -> Option<Surface> {
    let most = touched.into_iter().max().filter(|&most| most > 0)?;
    let index = touched.iter().position(|&count| count == most)?;
    Some(Surface::ALL[index])
}

/// Facing after one step of moving along `direction`: smooth for small turns, at once
/// for large ones. Port of C++ `FacingMovementStep`.
fn turn_towards(facing: f32, [x, y]: [f32; 2]) -> f32 {
    fn wrap(mut degrees: f32) -> f32 {
        while degrees > 180.0 {
            degrees -= 360.0;
        }
        while degrees < -180.0 {
            degrees += 360.0;
        }
        degrees
    }
    let target = wrap(y.atan2(x).to_degrees() + 90.0);
    let turn = wrap(target - wrap(facing));
    if turn.abs() >= 20.0 {
        target
    } else {
        wrap(facing + turn * 0.35)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_turn_to_where_they_walk() {
        assert_eq!(turn_towards(0.0, [1.0, 0.0]), 90.0, "east at once");
        assert_eq!(turn_towards(0.0, [0.0, -1.0]), 0.0, "south");
        let north = turn_towards(170.0, [0.0, 1.0]);
        assert!((north - 173.5).abs() < 1e-3, "smoothly: {north}");
    }

    #[test]
    fn the_camera_turns_with_momentum() {
        let mut state = PhysicsState::default();
        let mut io = PhysicsIO {
            torque: 1.0,
            ..Default::default()
        };
        turn(&mut state, &mut io);
        let first = io.yaw;
        assert!(first > 0.0);
        turn(&mut state, &mut io);
        assert!(io.yaw - first > first, "accelerates");
        io.torque = 0.0;
        for _ in 0..100 {
            turn(&mut state, &mut io);
        }
        assert_eq!(state.yaw_vel, 0.0, "stops");
    }

    #[test]
    fn impulses_wear_off() {
        let mut state = PhysicsState::default();
        let mut io = PhysicsIO {
            x_impulse: 4.0,
            ..Default::default()
        };
        state.vel[2] = 3.0;
        take_impulse(&mut state, &mut io);
        assert_eq!((state.vel, io.x_impulse), ([4.0, 0.0, 0.0], 2.0));
    }
}
