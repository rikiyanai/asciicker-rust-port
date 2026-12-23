//! Directions. Port of C++ `engine/facing_space.h`.

/// Turn `degrees` into the range from -180 to 180.
pub(super) fn wrap_degrees(degrees: f32) -> f32 {
    // C++ only has the loops, which never end for huge numbers from a hostile client.
    let mut degrees = if degrees.abs() > 3600.0 {
        degrees % 360.0
    } else {
        degrees
    };
    while degrees > 180.0 {
        degrees -= 360.0;
    }
    while degrees < -180.0 {
        degrees += 360.0;
    }
    degrees
}

/// The facing of someone who moves along `[dx, dy]`: 0 = south, 90 = east, 180 = north.
pub fn facing_towards(dx: f32, dy: f32) -> f32 {
    let east = (dy.atan2(dx) as f64 * 180.0 / std::f64::consts::PI) as f32;
    let facing = wrap_degrees(east + 90.0);
    if facing == -180.0 { 180.0 } else { facing }
}

/// Facing after one step along `[dx, dy]`: smooth for small turns, at once for large ones.
pub(super) fn turn_towards(facing: f32, dx: f32, dy: f32) -> f32 {
    let target = facing_towards(dx, dy);
    let turn = wrap_degrees(target - wrap_degrees(facing));
    if turn.abs() >= 20.0 {
        target
    } else {
        wrap_degrees(facing + turn * 0.35)
    }
}

/// The input force that moves someone with `yaw` along `world`.
pub fn local_force(world: [f32; 2], yaw: f32) -> [f32; 2] {
    let (sin, cos) = radians(yaw).sin_cos();
    [
        world[0] * cos + world[1] * sin,
        -world[0] * sin + world[1] * cos,
    ]
}

/// The direction in the world of a force relative to `yaw`.
pub(super) fn world_direction([x, y]: [f32; 2], yaw: f32) -> [f32; 2] {
    let (sin, cos) = radians(yaw).sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

fn radians(degrees: f32) -> f32 {
    (degrees as f64 * (std::f64::consts::PI / 180.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_turn_to_where_they_walk() {
        assert_eq!(turn_towards(0.0, 1.0, 0.0), 90.0, "east at once");
        assert_eq!(turn_towards(0.0, 0.0, -1.0), 0.0, "south");
        let north = turn_towards(170.0, 0.0, 1.0);
        assert!((north - 173.5).abs() < 1e-3, "smoothly: {north}");
    }

    #[test]
    fn huge_angles_are_wrapped() {
        assert_eq!(wrap_degrees(540.0), 180.0);
        assert_eq!(wrap_degrees(-190.0), 170.0);
        assert!(wrap_degrees(1e30).abs() <= 180.0);
    }

    #[test]
    fn local_forces_undo_the_yaw() {
        let local = local_force([0.3, -0.4], 70.0);
        let [x, y] = world_direction(local, 70.0);
        assert!((x - 0.3).abs() < 1e-6 && (y + 0.4).abs() < 1e-6);
    }
}
