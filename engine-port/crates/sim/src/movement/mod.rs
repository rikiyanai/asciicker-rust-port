//! How players and NPCs move: walking, jumping, swimming, riding and flying.
//!
//! Port of C++ `server/mp_step.cpp` and of what `server/server_tick.cpp` does around it.
//! Heights are raw map heights and speeds are per 60 Hz frame.

mod actor;
mod facing;
mod ground;
mod obstacle;
pub mod ski;
mod soup;
pub mod spherical;
mod step;
mod sweep;
pub mod testing;

pub use actor::Actor;
pub use facing::{facing_towards, local_force};
pub use ground::{item_height, material_below, standing_height};
pub use obstacle::first_obstacle;
pub use soup::{Area, Face, Soup, TerrainPatch};
pub use step::{MAX_STEP_UP, step};

use serde::Deserialize;

use crate::catalog::Part;
use spherical::{Sphere, SpherePose};

pub const HEIGHT_SCALE: f32 = 16.0;
/// Time covered by one step, in microseconds.
pub const STEP_US: u64 = 15_000;
pub const STEPS_PER_TICK: u32 = 2;

/// Time covered by one step in 60 Hz frames.
const STEP_FRAMES: f32 = 15_000.0 * (60.0 / 1_000_000.0);
const XY_SPEED: f32 = 0.1495;
/// What friction leaves of a speed after one frame.
const DAMPING: f32 = 0.9;
/// The speed that a character on foot gets to on level ground.
pub const FULL_SPEED: f32 = 7.95;
/// Contact from which a character counts as standing on something.
const GROUNDED: f32 = 1.0;

/// What a character rides on, in the order of C++ `MOUNT` and the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mount {
    #[default]
    None,
    Wolf,
    Bee,
}

impl Mount {
    /// The server treats unknown mounts as none.
    pub fn from_wire(mount: u8) -> Self {
        match mount {
            1 => Self::Wolf,
            2 => Self::Bee,
            _ => Self::None,
        }
    }
}

/// Degrees from one direction to the other, the short way round.
pub fn turn_between(from: f32, to: f32) -> f32 {
    facing::wrap_degrees(to - from)
}

/// Radius of a character in world units.
pub fn radius(mount: Mount) -> f32 {
    let cells = if mount == Mount::None { 2.0 } else { 3.0 };
    cells / 12.0 * 8.0
}

/// Raw height of a character.
pub fn height(mount: Mount) -> f32 {
    let cells = if mount == Mount::None { 7.0f32 } else { 9.0 };
    cells * 2.0 / 3.0 / 30.0f64.to_radians().cos() as f32 * HEIGHT_SCALE
}

/// What a character carries from one step to the next (C++ `MpStepState`).
#[derive(Debug, Clone, PartialEq)]
pub struct MoveState {
    /// x and y in world units, z as raw height.
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    /// Degrees by which the forces of the input are turned.
    pub yaw: f32,
    /// Degrees: 0 = south, 90 = east. Kept while standing still.
    pub facing: f32,
    /// Counter that drives the walk animation, -1 for standing.
    pub walk: i32,
    /// Angle of the climb in radians.
    pub slope: f32,
    /// How firmly the character stands, see [`MoveState::is_grounded`].
    pub contact: f32,
    /// What the character touched last: 0 to 5, 6 in water.
    pub material: i32,
    /// For how many steps the character has pushed without getting away.
    pub held: u32,
    /// Knockback that still has to act.
    pub impulse: [f32; 2],
    /// How much the ground below skis rises along x and y. `None` in the air, without skis and
    /// before the first step on them.
    pub snow: Option<[f32; 2]>,
    /// Where the character is on a spherical world, once it moved there.
    pub sphere: Option<SpherePose>,
}

impl MoveState {
    /// Standing on the ground at `pos`.
    pub fn standing(pos: [f32; 3]) -> Self {
        Self {
            pos,
            vel: [0.0; 3],
            yaw: 0.0,
            facing: 0.0,
            walk: -1,
            slope: 0.0,
            contact: GROUNDED,
            material: 0,
            held: 0,
            impulse: [0.0; 2],
            snow: None,
            sphere: None,
        }
    }

    pub fn is_grounded(&self) -> bool {
        self.contact >= GROUNDED
    }

    /// Advance the walk animation.
    fn advance_walk(&mut self, distance: f32) {
        let distance = distance as i32;
        // On the sphere C++ also turns the -1 of those who stand into the largest number.
        if distance > 0 {
            self.walk = self.walk.wrapping_add(distance) & i32::MAX;
        }
    }
}

/// How an animal walks that turns its body before it goes somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gait {
    /// How fast, compared with a character on foot.
    pub pace: f32,
    /// Degrees by which it can turn in a tick.
    pub turn: f32,
}

/// What a character wants to do (C++ `MpStepInput`). All numbers must be finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveInput {
    /// Where to: right, ahead (both relative to `yaw`) and, for those who `fly`, up. The
    /// length of the first two up to 1 is the speed.
    pub force: [f32; 3],
    pub yaw: f32,
    pub jump: bool,
    /// Move through the air as in the debug mode of the server.
    pub fly: bool,
    /// Glide on skis. This does nothing for those who ride, fly or swim.
    pub ski: bool,
    /// How fast compared with everybody else.
    pub pace: f32,
}

impl MoveInput {
    /// `depth` is how far the character is under water, from 0 to 1.
    fn uses_skis(&self, mount: Mount, depth: f32) -> bool {
        self.ski && !self.fly && mount == Mount::None && depth <= 0.1
    }
}

impl Default for MoveInput {
    fn default() -> Self {
        Self {
            force: [0.0; 3],
            yaw: 0.0,
            jump: false,
            fly: false,
            ski: false,
            pace: 1.0,
        }
    }
}

/// A block placed by a player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub item_id: u16,
    /// Center of the bottom.
    pub pos: [f32; 3],
    pub half_extent: f32,
    pub height: f32,
    pub parts: &'static [Part],
    /// Counterclockwise quarter turns.
    pub turn: u8,
}

impl Block {
    /// The lowest and the highest corner of each part.
    pub fn boxes(&self) -> impl Iterator<Item = [[f32; 3]; 2]> {
        let half = f64::from(self.half_extent);
        let scale = [half, half, self.height.into()];
        self.parts.iter().map(move |&part| {
            let [low, high] = (0..self.turn).fold(part, |[low, high], _| {
                [[-high[1], low[0], low[2]], [-low[1], high[0], high[2]]]
            });
            [low, high].map(|corner| {
                [0, 1, 2].map(|i| (f64::from(self.pos[i]) + scale[i] * f64::from(corner[i])) as f32)
            })
        })
    }
}

/// The map as characters feel it.
pub trait Surroundings: Send + Sync {
    /// Add the terrain patches and then the mesh faces that touch `area`.
    ///
    /// Where a character touches several things at once the first one counts, so the order
    /// has to be that of C++ `QueryTerrain` and `QueryWorld`.
    fn collect(&self, area: &Area, soup: &mut Soup);

    /// Raw height of the terrain with its raised cells, `None` beside the map.
    /// C++ `SvrSampleTerrainHeight`.
    fn terrain_height(&self, x: f32, y: f32) -> Option<f32>;

    /// Raw height of the terrain without raised cells. C++ `HitTerrain` straight down.
    fn ground_below(&self, x: f64, y: f64) -> Option<f32>;

    /// Whether steps onto something low throw characters up, some who push get stuck and some fall
    /// below the ground, and whether weapons go through walls, as in C++. Only for comparisons with
    /// recordings.
    fn has_faults_of_cpp(&self) -> bool {
        false
    }
}

/// Everything about a step that is the same for all characters.
#[derive(Clone, Copy)]
pub struct StepWorld<'a> {
    pub map: &'a dyn Surroundings,
    /// In the order in which they were placed.
    pub blocks: &'a [Block],
    /// Set where the map covers a sphere.
    pub sphere: Option<&'a Sphere>,
    /// Raw height of the water.
    pub water: f32,
    /// Time at the end of the step.
    pub time_us: u64,
}

/// What a character stands on. The numbers are those of the protocol, where 0 is nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportSource {
    Terrain = 1,
    Mesh = 2,
    Block = 3,
    Water = 4,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Support {
    pub source: SupportSource,
    /// Raw height of the surface.
    pub z: f32,
    /// Item id of the block, for [`SupportSource::Block`].
    pub block: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StepResult {
    pub grounded: bool,
    /// Whether the character touched the ground again in this step.
    pub landed: bool,
    pub speed: f32,
    /// How far the character is under water, from 0 to 1.
    pub depth: f32,
    /// The surface below or around the feet.
    pub support: Option<Support>,
}
