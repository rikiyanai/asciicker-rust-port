//! One step of a character on the flat world. Port of C++ `MpStepOnce`.

use std::f32::consts::PI;

use super::facing::{turn_towards, world_direction, wrap_degrees};
use super::soup::{Area, Soup};
use super::sweep::{dot, first_hit};
use super::*;

/// How far a character steps up without a jump.
pub const MAX_STEP_UP: f32 = HEIGHT_SCALE * 1.5;
/// How deep in a surface characters may be to stand up on it.
const STEP_OUT: f32 = HEIGHT_SCALE * 2.0;
/// Characters stand this far above the surface below them.
const HOVER: f32 = 0.25;
const JUMP_SPEED: f32 = 10.0;
const MAX_RISE: f32 = 20.0;
const MAX_CONTACT: f32 = 5.0;
/// Contact of those who have stood or walked for a few steps.
const FIRM: f32 = 3.0;
/// Those who push and do not move for so many steps slide along whatever they touch.
const PATIENCE: u32 = 2;
/// Bees do not rise further than this above everything around them.
const BEE_CEILING: f32 = 100.0;
const MAX_BOUNCES: usize = 10;
/// Characters stop this far from what they hit, in radii.
const GAP: f32 = 0.01;
const MATERIAL_WATER: i32 = 6;

/// Move a character by one step.
pub fn step(
    prev: &MoveState,
    input: &MoveInput,
    mount: Mount,
    world: &StepWorld,
) -> (MoveState, StepResult) {
    let mut next = prev.clone();
    next.yaw = wrap_degrees(input.yaw);
    if let Some(sphere) = world.sphere {
        let result = spherical::advance(&mut next, input, mount, world, sphere);
        return (next, result);
    }

    let (radius, height) = (radius(mount), height(mount));
    let is_bee = mount == Mount::Bee;
    let has_faults = world.map.has_faults_of_cpp();
    let on_skis = input.uses_skis(mount, depth(prev.pos[2], world.water, height));
    let is_moving = if on_skis {
        next.glide(input)
    } else {
        let is_moving = accelerate(&mut next, input).is_some();
        limit_speed(&mut next, input, mount, world.water, |state, speed| {
            state.advance_walk(if is_bee { 24.0 } else { 64.0 } * speed);
        });
        is_moving
    };
    rise_or_sink(&mut next, input, mount, world);

    let soup = collect(world, next.pos, next.vel, radius, height);
    let mut sweep = sweep(prev, &next, input, mount, &soup, false);
    let has_moved = |pos: [f32; 3]| (0..2).any(|i| (pos[i] - prev.pos[i]).abs() > 0.001);
    let is_stuck = is_moving && prev.held >= PATIENCE && !has_moved(sweep.pos);
    if is_stuck {
        // In C++ this goes on for ever.
        let sliding = self::sweep(prev, &next, input, mount, &soup, true);
        if has_moved(sliding.pos) {
            sweep = sliding;
        }
    }
    let mut ground = sweep.ground;
    // C++ makes speed of this too, which throws the character up.
    let lift = if has_faults { 0.0 } else { sweep.lift };
    next.vel = [
        (sweep.pos[0] - next.pos[0]) / (XY_SPEED * STEP_FRAMES),
        (sweep.pos[1] - next.pos[1]) / (XY_SPEED * STEP_FRAMES),
        (sweep.pos[2] - lift - next.pos[2]) / STEP_FRAMES,
    ];
    let [vx, vy, vz] = next.vel;
    let climb = vz.max(0.0) / HEIGHT_SCALE * 4.0;
    next.slope = climb.atan2(XY_SPEED * (vx * vx + vy * vy).sqrt());

    if is_moving || ground <= 0.0 || vx.abs() > 0.1 || vy.abs() > 0.1 || vz.abs() > 1.6 {
        next.pos = sweep.pos;
    } else {
        // Do not creep down slopes.
        next.vel = [0.0; 3];
    }

    // Look again around the new position if there is nothing below it in the first soup.
    let mut retried = None;
    let mut support = support_at(&soup, next.pos, STEP_OUT);
    if support.is_none() {
        let around = retried.insert(collect(world, next.pos, [0.0; 3], radius, height));
        support = support_at(around, next.pos, STEP_OUT);
        if support.is_none() && next.pos[2] < world.water - HEIGHT_SCALE {
            support = support_at(around, next.pos, height);
        }
    }
    let highest_step = prev.pos[2] + MAX_STEP_UP;
    let may_rise = input.jump || is_bee || !prev.is_grounded();
    let is_falling = !input.jump && !is_bee && prev.vel[2] <= 0.0;
    let is_too_high = |support: Support| {
        let is_out_of_reach = !may_rise || is_falling && support.block.is_some();
        is_out_of_reach && support.z > highest_step
    };
    if support.is_some_and(|support| support.block.is_some() && is_too_high(support)) {
        // In C++ such blocks hide the ground, and those who fall rise to them.
        let soup = retried.as_ref().unwrap_or(&soup);
        let reach = highest_step - next.pos[2];
        support = support_at(soup, next.pos, reach).or(support);
    }
    if let Some(support) = support
        && !input.fly
        && !is_too_high(support)
    {
        stand_at(&mut next, &mut ground, support.z + HOVER);
    }
    if !may_rise && !input.fly && next.pos[2] > highest_step {
        // Nobody asked for this: the way out of a collision led up.
        let soup = retried.as_ref().unwrap_or(&soup);
        let floor = soup.floor_below(next.pos, height * 4.0, highest_step);
        if floor.is_none_or(|floor| next.pos[2] > floor + MAX_STEP_UP) {
            next.pos[2] = floor.unwrap_or(prev.pos[2]) + HOVER;
            next.vel[2] = next.vel[2].min(0.0);
            next.slope = 0.0;
            ground = ground.max(1.0);
        }
    }
    if !input.fly && !is_bee && next.pos[2] < world.water - 0.1 {
        stand_at(&mut next, &mut ground, world.water);
        support = Some(Support {
            source: SupportSource::Water,
            z: world.water,
            block: None,
        });
    }

    if !has_faults && !input.fly {
        let soup = retried.as_ref().unwrap_or(&soup);
        if let Some(z) = way_up(world.map, soup, next.pos, height) {
            // In C++ whoever sinks into a cliff ends up in the water below the ground, or wades
            // through level ground.
            stand_at(&mut next, &mut ground, z + HOVER);
            support = None;
        }
    }

    if !has_moved(next.pos) {
        let is_held = is_moving && !has_faults && (next.pos[2] - prev.pos[2]).abs() < 0.5;
        next.held = if is_held { prev.held + 1 } else { 0 };
    } else if !is_stuck {
        next.held = 0;
    }

    let soup_below = retried.as_ref().unwrap_or(&soup);
    next.snow = on_skis.then(|| soup_below.slope_below(next.pos)).flatten();
    let depth = depth(next.pos[2], world.water, height);
    if depth > 0.1 {
        next.material = MATERIAL_WATER;
    } else if let Some(material) = sweep.material {
        next.material = material;
    }

    next.contact = (next.contact + ground.max(0.0)).min(MAX_CONTACT);
    let landed = !prev.is_grounded() && next.is_grounded();
    if input.jump && (next.is_grounded() || is_bee) {
        next.contact = 0.0;
        if !is_bee || next.pos[2] < soup.max_height + BEE_CEILING {
            next.vel[2] = if !has_faults && !is_bee && prev.contact < FIRM {
                // Whoever has only just touched something may still rise from the last jump. In
                // C++ each touch makes them faster, and they fly up beside a block.
                next.vel[2].max(JUMP_SPEED)
            } else {
                next.vel[2].max(0.0) + JUMP_SPEED
            };
        }
    }
    let grounded = next.is_grounded();
    fade_contact(prev, &mut next, ground);
    next.vel[2] = next.vel[2].min(MAX_RISE);

    if is_bee {
        if !grounded {
            // The wings beat faster on the way up.
            next.advance_walk(next.vel[2].max(1.0) * 64.0 * 2.0);
        } else if !is_moving {
            next.walk = -1;
        }
    }

    let [vx, vy, _] = next.vel;
    let result = StepResult {
        grounded,
        landed,
        speed: (vx * vx + vy * vy).sqrt(),
        depth,
        support,
    };
    (next, result)
}

/// Turn and speed up along the force, if there is one. Returns its direction in the world.
pub(super) fn accelerate(state: &mut MoveState, input: &MoveInput) -> Option<[f32; 2]> {
    let force = force(input);
    if force == 0.0 {
        return None;
    }
    let [x, y] = [input.force[0], input.force[1]];
    let length = (x * x + y * y).sqrt();
    let [dx, dy] = world_direction([x / length, y / length], state.yaw);
    state.facing = turn_towards(state.facing, dx, dy);
    // In C++ the least speed upwards of those who stand still counts as a wall that they climb,
    // and there they never speed up.
    let uphill = if state.held >= PATIENCE {
        1.0
    } else {
        state.slope.cos()
    };
    state.vel[0] += STEP_FRAMES * dx * uphill * input.pace;
    state.vel[1] += STEP_FRAMES * dy * uphill * input.pace;
    Some([dx, dy])
}

/// Length of the force from 0 to 1.
fn force(input: &MoveInput) -> f32 {
    let [x, y, _] = input.force;
    let length = (x * x + y * y).sqrt();
    if length < 0.01 { 0.0 } else { length.min(1.0) }
}

/// Speed limit and friction. Tells `walk` the speed of those who move.
pub(super) fn limit_speed(
    state: &mut MoveState,
    input: &MoveInput,
    mount: Mount,
    water: f32,
    walk: impl Fn(&mut MoveState, f32),
) {
    let force = force(input);
    let [vx, vy, z] = [state.vel[0], state.vel[1], state.pos[2]];
    let mut speed_squared = vx * vx + vy * vy;
    if speed_squared < 1.0 && force == 0.0 {
        state.vel[0] = 0.0;
        state.vel[1] = 0.0;
        if mount != Mount::Bee {
            state.walk = -1;
        }
        return;
    }

    // Without a force this stops the character at once.
    let limit = (27.0 - 17.0 * (water - z) / height(mount))
        .max(10.0)
        .min(27.0 * force * force * force);
    let limit_squared = limit * limit;
    if speed_squared > limit_squared {
        let slowdown = (limit_squared / speed_squared).sqrt();
        speed_squared = limit_squared;
        state.vel[0] *= slowdown;
        state.vel[1] *= slowdown;
    }
    state.walk = state.walk.max(0);
    walk(state, speed_squared.sqrt());

    let damping = DAMPING.powf(STEP_FRAMES);
    state.vel[0] *= damping;
    state.vel[1] *= damping;
}

/// Gravity or flight, buoyancy, the drag of the water and knockback.
pub(super) fn rise_or_sink(
    state: &mut MoveState,
    input: &MoveInput,
    mount: Mount,
    world: &StepWorld,
) {
    let height = height(mount);
    let z = state.pos[2];
    if input.fly {
        if input.force[2].abs() > 0.001 {
            state.vel[2] += STEP_FRAMES * input.force[2];
        }
        state.vel[2] *= DAMPING.powf(STEP_FRAMES);
    } else {
        // Bob on the waves.
        let wave = 2.0 * ((world.time_us >> 10) & 0x7FF) as f32 * PI / 2048.0;
        let amplitude = if force(input) > 0.0 { 0.1 } else { 0.05 };
        let center = 0.78 + amplitude * wave.sin();
        let lift = (world.water - (z + center * height)) / (2.0 * center * height);
        state.vel[2] += STEP_FRAMES * lift.max(-center).min(1.0 - center);
    }

    let depth = depth(z, world.water, height);
    let xy_drag = (1.0 - 0.5 * depth).powf(STEP_FRAMES);
    state.vel[0] *= xy_drag;
    state.vel[1] *= xy_drag;
    state.vel[2] *= if mount == Mount::Bee && state.vel[2] < 0.0 {
        (1.0f32 - 0.1).powf(STEP_FRAMES)
    } else {
        (1.0 - 0.1 * depth).powf(STEP_FRAMES)
    };

    let [x, y] = state.impulse;
    state.vel[0] += x;
    state.vel[1] += y;
    if x.abs() + y.abs() > 1.0 && state.vel[2] > 0.0 {
        state.vel[2] = 0.0;
    }
    state.impulse = [x * 0.5, y * 0.5];
}

/// How far a character at `z` is under water, from 0 to 1.
fn depth(z: f32, water: f32, height: f32) -> f32 {
    ((water - z) / height).clamp(0.0, 1.0)
}

/// Contact wears off, but not in the step in which the character lands.
pub(super) fn fade_contact(prev: &MoveState, next: &mut MoveState, ground: f32) {
    let has_landed = next.is_grounded() && !prev.is_grounded() && ground > 0.0;
    next.contact *= DAMPING;
    if has_landed {
        next.contact = next.contact.max(GROUNDED);
    }
}

/// Raw height at which those can stand whose middle is under the terrain, or who are too deep in
/// level ground to step out of it. `None` if something down there can carry them, such as the floor
/// of a cave.
fn way_up(map: &dyn Surroundings, soup: &Soup, pos: [f32; 3], height: f32) -> Option<f32> {
    let [x, y, z] = pos;
    let middle = z + height / 2.0;
    let level = soup.support_between(x, y, z + STEP_OUT, middle);
    let is_in_ground = map.ground_below(x.into(), y.into())? > middle
        || level.is_some_and(|support| support.source == SupportSource::Terrain);
    if !is_in_ground || soup.floor_below(pos, f32::INFINITY, z + HOVER).is_some() {
        return None;
    }
    standing_height(map, [x, y], height)
}

fn stand_at(state: &mut MoveState, ground: &mut f32, z: f32) {
    state.pos[2] = z;
    state.vel[2] = state.vel[2].max(0.0);
    *ground = ground.max(1.0);
}

fn collect(world: &StepWorld, pos: [f32; 3], vel: [f32; 3], radius: f32, height: f32) -> Soup {
    let [vx, vy, vz] = vel.map(|v| v * STEP_FRAMES);
    // C++ leaves out the unit of the horizontal speed here and looks further than needed.
    let area = Area::around_path(pos, [vx, vy], radius);
    let motion = [XY_SPEED * vx, XY_SPEED * vy, vz * 2.0 / height * radius];
    let mut soup = Soup::new(radius, height, world.water, pos, motion);
    world.map.collect(&area, &mut soup);
    for block in world.blocks {
        soup.add_block(block, &area);
    }
    soup
}

/// The highest surface from just below the feet to `reach` above them.
fn support_at(soup: &Soup, [x, y, z]: [f32; 3], reach: f32) -> Option<Support> {
    soup.support_between(x, y, z - HOVER - 0.02, z + reach)
}

/// Where a sweep ended.
struct Sweep {
    pos: [f32; 3],
    /// How much of the way up was a step onto something low.
    lift: f32,
    /// How level the most level surface was that the character touched, 0 for none.
    ground: f32,
    /// What the character touched most often.
    material: Option<i32>,
}

/// Move by the velocity of `next`, sliding along whatever is in the way.
fn sweep(
    prev: &MoveState,
    next: &MoveState,
    input: &MoveInput,
    mount: Mount,
    soup: &Soup,
    may_slide: bool,
) -> Sweep {
    let half_height = height(mount) * 0.5;
    let (mul_xy, mul_z) = (soup.mul_xy, soup.mul_z);
    // From here on the character is a sphere with radius 1.
    let mut center = [
        next.pos[0] * mul_xy,
        next.pos[1] * mul_xy,
        (next.pos[2] + half_height) * mul_z,
    ];
    let mut motion = [
        XY_SPEED * next.vel[0] * STEP_FRAMES * mul_xy,
        XY_SPEED * next.vel[1] * STEP_FRAMES * mul_xy,
        next.vel[2] * STEP_FRAMES * mul_z,
    ];
    let mut lift = 0.0;
    let mut ground = 0.0f32;
    let mut touched = [0; 6];
    let mut may_step_up = !input.jump && !input.fly && mount != Mount::Bee && prev.is_grounded();

    for _ in 0..MAX_BOUNCES {
        let is_still = motion[0].abs() <= 0.002 && motion[1].abs() <= 0.002;
        if is_still && motion[2].abs() <= 0.001 {
            break;
        }
        let Some(hit) = first_hit(soup, &center, &motion, may_slide) else {
            center = std::array::from_fn(|i| center[i] + motion[i]);
            break;
        };
        touched[hit.material as usize] += 1;

        let path = motion.map(|m| m * hit.time);
        let normal: [f32; 3] = std::array::from_fn(|i| center[i] + path[i] - hit.contact[i]);
        let length = dot(&path, &path).sqrt();
        let ratio = if length > GAP {
            (length - GAP) / length
        } else {
            0.0
        };
        center = std::array::from_fn(|i| center[i] + path[i] * ratio);
        let remaining = (1.0 - hit.time).min(0.99);
        motion = motion.map(|m| m * remaining);

        if may_step_up && hit.time < 0.2 && normal[2] < 0.8 {
            // Lift those who walk against a low step, once.
            may_step_up = false;
            let step = soup.support_between(
                (center[0] + motion[0]) / mul_xy,
                (center[1] + motion[1]) / mul_xy,
                prev.pos[2] - HOVER + 0.05,
                prev.pos[2] + MAX_STEP_UP,
            );
            let z = center[2] / mul_z - half_height;
            if let Some(support) = step.filter(|step| step.z + HOVER > z + 0.05) {
                let top = support.z + HOVER;
                lift = top - z;
                center[2] = (top + half_height) * mul_z;
                motion[2] = motion[2].max(0.0);
                ground = ground.max(1.0);
                continue;
            }
        }

        let into = dot(&motion, &normal);
        motion = std::array::from_fn(|i| motion[i] - normal[i] * into);
        ground = ground.max(normal[2]);
    }

    let mut material = None;
    let mut most = 0;
    for (i, &count) in touched.iter().enumerate() {
        if count > most {
            most = count;
            material = Some(i as i32);
        }
    }
    Sweep {
        pos: [
            center[0] / mul_xy,
            center[1] / mul_xy,
            center[2] / mul_z - half_height,
        ],
        lift,
        ground,
        material,
    }
}
