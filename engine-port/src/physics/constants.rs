//! Physics constants of C++ physics.cpp. Speeds are per 60 Hz frame.

/// Physics simulation frequency in Hz: one step every 15 ms.
pub const PHYSICS_HZ: f64 = 1000.0 / 15.0;

/// Length of a step in 60 Hz frames.
pub const STEP_FRAMES: f32 = 15_000.0 * (60.0 / 1_000_000.0);

/// How many surfaces a character can hit in one step.
pub const MAX_SUBSTEPS: u32 = 10;

/// Limit of the horizontal speed, squared. Lowered by up to 17 under water.
pub const MAX_SPEED_SQUARED: f32 = 27.0;

/// Least value the water can lower `MAX_SPEED_SQUARED` to.
pub const MAX_SPEED_SQUARED_WATER: f32 = 10.0;

/// Upward speed added by a jump.
pub const JUMP_VELOCITY: f32 = 10.0;

/// Fastest upward speed.
pub const MAX_RISE: f32 = 20.0;

/// How far a bee can fly above everything around it.
pub const BEE_CEILING: f32 = 100.0;

/// Center of mass as a fraction of the height. Gravity in air is the same number.
pub const BUOYANCY_CENTER: f32 = 0.78;

/// Fastest turn of the camera.
pub const MAX_YAW_VEL: f32 = 10.0;

/// What is left of a speed after one frame.
pub const VEL_DAMPING: f32 = 0.9;

/// What is left of an impulse after one step.
pub const IMPULSE_DRAIN: f32 = 0.5;

/// Accumulated ground contact from which a character stands on the ground.
pub const GROUNDED_THRESHOLD: f32 = 1.0;

/// Most ground contact that can accumulate.
pub const GROUNDED_MAX_ACCUM: f32 = 5.0;

/// What is left of the ground contact after one step.
pub const GROUNDED_DECAY: f32 = 0.9;

/// World units per frame at a horizontal speed of 1.
pub const XY_SPEED: f32 = 0.13;

/// Horizontal motion too small to matter, relative to the radius of the character.
pub const XY_THRESH: f32 = 0.002;

/// Vertical motion too small to matter, relative to half the height of the character.
pub const Z_THRESH: f32 = 0.001;

/// Distance kept from surfaces, relative to the radius of the character.
pub const SAFE_DISTANCE: f32 = 0.01;
