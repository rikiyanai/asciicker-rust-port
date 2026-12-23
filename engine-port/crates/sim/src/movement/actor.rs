//! A player or NPC between the steps. Port of the physics part of C++ `ServerTick`.

use super::facing::{local_force, wrap_degrees};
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
            // C++ does not wrap this, so that players who turned around once never rest.
            && wrap_degrees(input.yaw - state.yaw).abs() <= 0.01
            && state.is_grounded()
            && self.depth <= 0.1
            && self.support.is_some_and(is_supported)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Flat;
    use super::super::{Block, SupportSource};
    use super::*;

    const GROUND: f32 = 100.0;

    fn world(blocks: &[Block]) -> StepWorld<'_> {
        StepWorld {
            map: &Flat(GROUND as u16),
            blocks,
            sphere: None,
            water: 55.0,
            time_us: 0,
        }
    }

    fn standing() -> Actor {
        Actor::standing([0.0, 0.0, GROUND])
    }

    fn walking(ahead: f32) -> MoveInput {
        MoveInput {
            force: [0.0, ahead, 0.0],
            ..Default::default()
        }
    }

    #[test]
    fn players_come_to_rest_and_wake_up_again() {
        let mut player = standing();
        let idle = MoveInput::default();
        for _ in 0..30 {
            assert!(player.step_player(&walking(1.0), Mount::None, &world(&[])));
        }
        let steps = (0..100).find(|_| !player.step_player(&idle, Mount::None, &world(&[])));
        assert!(steps.is_some_and(|steps| steps < 40), "{steps:?}");
        assert_eq!(player.state.vel, [0.0; 3]);
        assert_eq!(player.state.walk, -1);
        assert_eq!(
            player.support.map(|s| s.source),
            Some(SupportSource::Terrain)
        );

        let at = player.state.pos;
        player.state.impulse = [5.0, 0.0];
        assert!(player.step_player(&idle, Mount::None, &world(&[])));
        assert!(player.state.pos[0] > at[0], "knocked back");
        assert!(!player.step_player(&idle, Mount::None, &world(&[])) || player.state.vel[0] > 0.0);
    }

    #[test]
    fn a_resting_player_does_what_a_full_step_would_do() {
        let mut player = standing();
        let idle = MoveInput {
            yaw: 400.0,
            ..Default::default()
        };
        while player.step_player(&idle, Mount::None, &world(&[])) {}
        let (full, _) = step(&player.state, &idle, Mount::None, &world(&[]));
        for i in 0..3 {
            assert!((full.pos[i] - player.state.pos[i]).abs() < 0.01);
            assert!(full.vel[i].abs() < 0.01);
        }
        assert!(full.is_grounded());
        assert_eq!(full.walk, player.state.walk);
        assert_eq!(full.facing, player.state.facing);
    }

    #[test]
    fn npcs_walk_along_the_force_whatever_they_face() {
        for facing in [0.0, 90.0, -135.0] {
            let mut npc = standing();
            for _ in 0..30 {
                assert!(npc.step_npc([0.6, 0.0], facing, false, Mount::None, &world(&[])));
            }
            let [x, y, _] = npc.state.pos;
            assert!(x > 1.0 && y.abs() < 0.01, "facing {facing}: at {x}, {y}");
        }
    }

    #[test]
    fn npcs_without_a_goal_rest() {
        let mut npc = standing();
        npc.state.impulse = [3.0, 0.0];
        assert!(!npc.step_npc([0.0; 2], 45.0, false, Mount::None, &world(&[])));
        assert_eq!(npc.state.pos, [0.0, 0.0, GROUND]);
        assert_eq!(npc.state.facing, 45.0);
        assert!(npc.step_npc([0.0; 2], 45.0, true, Mount::None, &world(&[])));
        assert!(npc.state.vel[2] > 0.0, "jumps");
    }

    #[test]
    fn low_blocks_are_stepped_on_and_high_ones_are_walls() {
        let block = |height| Block {
            item_id: 7,
            pos: [0.0, 8.0, GROUND],
            half_extent: 4.0,
            height,
        };
        for (height, item) in [(16.0, Some(7)), (40.0, None)] {
            let blocks = [block(height)];
            let mut player = standing();
            let mut highest = GROUND;
            let mut stood_on = None;
            for _ in 0..40 {
                player.step_player(&walking(1.0), Mount::None, &world(&blocks));
                highest = highest.max(player.state.pos[2]);
                stood_on = stood_on.or(player.support.and_then(|support| support.block));
            }
            assert_eq!(stood_on, item);
            let expected = if item.is_some() { height } else { 0.0 };
            assert!((highest - GROUND - expected).abs() < 1.0, "{highest}");
        }
    }
}
