//! Physics system: sphere collision, force integration, and Bevy FixedUpdate.
//!
//! Port of C++ physics.cpp: a character is a sphere that walks, jumps, swims and slides
//! along whatever it hits, in fixed steps of 15 ms. See [`step`].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

pub mod collision;
pub mod constants;
pub mod environment;
pub mod geometry;
pub mod soup;
pub mod step;

use crate::asset_loader::constants::{HEIGHT_CELLS, HEIGHT_SCALE, VISUAL_CELLS};
use crate::audio::{SoundCue, Surface, step_sounds};
use crate::render::assembly::MeshRegistry;
use crate::render::camera::GameCamera;
use crate::terrain::RuntimeTerrain;
use crate::world::RuntimeWorld;
use constants::PHYSICS_HZ;
use step::{Surroundings, step};

// ---------------------------------------------------------------------------
// PhysicsState (internal, not part of I/O boundary)
// ---------------------------------------------------------------------------

/// What a character carries from one step to the next.
///
/// Speeds are per 60 Hz frame, the vertical one in raw heights.
///
/// Fields are `pub(crate)` for encapsulation. External access via `vel()`.
#[derive(Resource, Default)]
pub struct PhysicsState {
    pub(crate) vel: [f32; 3],
    pub(crate) accum_contact: f32,
    pub(crate) yaw_vel: f32,
    /// Angle of the climb in radians.
    pub(crate) slope: f32,
    /// What it walks on.
    pub(crate) surface: Surface,
}

impl PhysicsState {
    /// A character that stands on the ground, as C++ `CreatePhysics` makes it.
    pub fn standing() -> Self {
        Self {
            accum_contact: 1.0,
            ..Self::default()
        }
    }

    /// Public accessor for velocity (used by benchmarks outside crate).
    pub fn vel(&self) -> [f32; 3] {
        self.vel
    }

    /// Zero out accumulated motion for deterministic replay/capture overrides.
    pub fn reset_motion(&mut self) {
        self.vel = [0.0; 3];
        self.yaw_vel = 0.0;
        self.slope = 0.0;
    }
}

// ---------------------------------------------------------------------------
// PhysicsIO (definitive field list)
// ---------------------------------------------------------------------------

/// The physics I/O resource bridging game systems and the physics simulation.
///
/// Fields are categorized as INPUT (game -> physics), I/O (bidirectional),
/// or OUTPUT (physics -> game).
#[derive(Resource)]
pub struct PhysicsIO {
    // INPUT (game -> physics): written by input system, read by physics
    /// Direction to walk in, in world space. Its length up to 1 is the speed.
    pub x_force: f32,
    pub y_force: f32,
    pub z_force: f32,
    pub torque: f32,
    /// Water surface Z coordinate; `f32::NEG_INFINITY` means no water.
    pub water: f32,

    // I/O (bidirectional):
    /// Set by input and by walls in the way, cleared by the jump or after the frame.
    pub jump: bool,
    pub fly: bool,
    pub x_impulse: f32,
    pub y_impulse: f32,

    // OUTPUT (physics -> game): written by physics, read by game/character
    pub pos: [f32; 3],
    /// Yaw of the camera in degrees.
    pub yaw: f32,
    /// Facing in degrees: 0 = south, 90 = east. Kept while standing still.
    pub player_dir: f32,
    pub player_stp: i32,
    pub grounded: bool,
    pub world_radius: f32,
    /// Raw height of the character.
    pub world_height: f32,
    /// Whether the character flies on a bee.
    pub is_bee: bool,
}

impl Default for PhysicsIO {
    fn default() -> Self {
        Self {
            x_force: 0.0,
            y_force: 0.0,
            z_force: 0.0,
            torque: 0.0,
            water: f32::NEG_INFINITY,
            jump: false,
            fly: false,
            x_impulse: 0.0,
            y_impulse: 0.0,
            pos: [0.0; 3],
            yaw: 0.0,
            player_dir: 0.0,
            player_stp: -1,
            grounded: false,
            world_radius: 1.0, // Safe non-zero default (overridden by plugin init)
            world_height: 1.0, // Safe non-zero default
            is_bee: false,
        }
    }
}

// ---------------------------------------------------------------------------
// PhysicsPlugin
// ---------------------------------------------------------------------------

/// Bevy plugin for the physics simulation.
///
/// Registers PhysicsIO and PhysicsState resources, sets up FixedUpdate
/// at 66Hz, and chains physics systems.
///
/// CRITICAL: Does NOT add CharacterPlugin or GamePlugin as sub-plugins.
/// main.rs registers all three independently; duplicates cause Bevy panic.
pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        // Formula-derived defaults (Human character)
        let height_cells: f32 = 7.0;
        let radius_cells: f32 = 2.0;
        let world_height =
            height_cells * 2.0 / 3.0 / (30.0_f32.to_radians().cos()) * HEIGHT_SCALE as f32;
        let world_radius = radius_cells / (3.0 * HEIGHT_CELLS as f32) * VISUAL_CELLS as f32;

        app.insert_resource(PhysicsIO {
            world_radius,
            world_height,
            water: f32::NEG_INFINITY,
            // F242 FIX: Match GameCamera default pos [0, 15, 0] so teleport
            // lands at terrain (0,15) where height > water_z (not (0,0) which
            // is underwater — terrain_z * HEIGHT_SCALE < water_z=55).
            pos: [0.0, 15.0, 0.0],
            yaw: GameCamera::default().yaw,
            ..Default::default()
        });
        app.insert_resource(PhysicsState::standing());
        app.add_message::<SoundCue>();
        app.insert_resource(Time::<Fixed>::from_hz(PHYSICS_HZ));

        app.add_systems(FixedUpdate, move_player);
        app.add_systems(
            RunFixedMainLoop,
            drop_missed_jump.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );

        info!("PhysicsPlugin registered (FixedUpdate at {PHYSICS_HZ}Hz)");
    }
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// The map as far as it is loaded.
#[derive(SystemParam)]
pub struct LoadedMap<'w> {
    terrain: Option<Res<'w, RuntimeTerrain>>,
    world: Option<Res<'w, RuntimeWorld>>,
    meshes: Option<Res<'w, MeshRegistry>>,
}

impl LoadedMap<'_> {
    pub fn surroundings(&self) -> Option<Surroundings<'_>> {
        Some(Surroundings {
            terrain: self.terrain.as_deref()?,
            world: self.world.as_deref()?,
            meshes: self.meshes.as_deref()?,
        })
    }
}

fn move_player(
    mut state: ResMut<PhysicsState>,
    mut io: ResMut<PhysicsIO>,
    map: LoadedMap,
    time: Res<Time<Fixed>>,
    mut cues: MessageWriter<SoundCue>,
) {
    let Some(surroundings) = map.surroundings() else {
        return;
    };
    let time_us = time.elapsed().as_micros() as u64;
    let outcome = step(&mut state, &mut io, &surroundings, time_us);
    cues.write_batch(step_sounds(&outcome));
}

/// Forget a jump that was not possible in the steps of this frame.
fn drop_missed_jump(
    mut io: ResMut<PhysicsIO>,
    time: Res<Time<Fixed>>,
    mut last_step: Local<std::time::Duration>,
) {
    if time.elapsed() != *last_step {
        *last_step = time.elapsed();
        io.jump = false;
    }
}
