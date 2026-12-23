//! A player or NPC between the steps. Port of the physics part of C++ `ServerTick`.

use super::facing::local_force;
use super::{Mount, MoveInput, MoveState, StepWorld, Support, step};

/// Forces and knockback up to this do nothing.
const NO_FORCE: f32 = 0.001;

#[derive(Debug, Clone, PartialEq)]
pub struct Actor {
    pub state: MoveState,
    /// How far the character is under water, from 0 to 1.
    pub depth: f32,
    /// What the character stood on after the last step.
    pub support: Option<Support>,
}

impl Actor {
    /// Standing on the ground at `pos`.
    pub fn standing(pos: [f32; 3]) -> Self {
        Self {
            state: MoveState::standing(pos),
            depth: 0.0,
            support: None,
        }
    }

    /// Move a living player by one step. Returns whether there was anything to do.
    pub fn step_player(&mut self, input: &MoveInput, mount: Mount, world: &StepWorld) -> bool {
        if self.is_player_at_rest(input, mount) {
            self.rest();
            self.state.walk = -1;
            self.state.slope = 0.0;
            return false;
        }
        self.advance(input, mount, world);
        true
    }

    /// Move a living NPC by one step. `force` is in the axes of the world. Returns whether
    /// there was anything to do.
    pub fn step_npc(
        &mut self,
        force: [f32; 2],
        facing: f32,
        jump: bool,
        mount: Mount,
        world: &StepWorld,
    ) -> bool {
        let is_at_rest = !jump
            && force.iter().all(|f| f.abs() <= NO_FORCE)
            && self.state.vel.iter().all(|v| v.abs() <= 0.01)
            && self.state.is_grounded();
        self.state.impulse = [0.0; 2];
        if is_at_rest {
            self.rest();
            self.state.facing = facing;
            return false;
        }
        // C++ takes `force` as relative to the facing here, so that its NPCs miss their goals.
        let [x, y] = local_force(force, facing);
        let input = MoveInput {
            force: [x, y, 0.0],
            yaw: facing,
            jump,
            fly: false,
        };
        self.advance(&input, mount, world);
        true
    }

    fn advance(&mut self, input: &MoveInput, mount: Mount, world: &StepWorld) {
        let (state, result) = step(&self.state, input, mount, world);
        self.state = state;
        self.depth = result.depth;
        self.support = result.support;
    }

    fn rest(&mut self) {
        self.state.vel = [0.0; 3];
        self.state.impulse = [0.0; 2];
    }

    /// Whether a player who does nothing stands safely enough to be left alone.
    fn is_player_at_rest(&self, input: &MoveInput, mount: Mount) -> bool {
        let state = &self.state;
        let is_supported = |s: Support| (state.pos[2] - s.z).abs() <= 0.5;
        mount != Mount::Bee
            && !input.jump
            && !input.fly
            && input.force.iter().all(|f| f.abs() <= NO_FORCE)
            && state.impulse.iter().all(|i| i.abs() <= NO_FORCE)
            && state.vel.iter().all(|v| v.abs() <= 2.0)
            && (input.yaw - state.yaw).abs() <= 0.01
            && state.is_grounded()
            && self.depth <= 0.1
            && self.support.is_some_and(is_supported)
    }
}
