//! A player or NPC between the steps. Port of the physics part of C++ `ServerTick`.

use super::facing::{facing_towards, local_force, world_direction, wrap_degrees};
use super::{
    FULL_SPEED, Gait, Mount, MoveInput, MoveState, STEPS_PER_TICK, StepWorld, Support,
    SupportSource,
};
use super::{height, radius, step};

/// Forces and knockback up to this do nothing.
const NO_FORCE: f32 = 0.001;
/// The part of its height that an animal goes into the water.
const WADING: f32 = 0.15;
/// Of a step on level ground with a mount: the speed for each unit of pace, and what is lost of it
/// at any pace, which would stop the slow ones. In C++ nobody is that slow.
const PACE_GAIN: f32 = 9.044;
const PACE_LOSS: f32 = 1.639;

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
            ..MoveInput::default()
        };
        self.advance(&input, mount, world);
        true
    }

    /// Move an animal by one step to where `input` wants it, or its rider. It turns only so fast
    /// and walks where its head points, does not jump, and does not go where it could not stand in
    /// the water. Returns false if something keeps it from walking.
    pub fn step_creature(
        &mut self,
        input: &MoveInput,
        gait: Gait,
        mount: Mount,
        world: &StepWorld,
    ) -> bool {
        let [x, y, up] = input.force;
        let strength = x.hypot(y);
        if strength <= NO_FORCE {
            let input = MoveInput {
                jump: false,
                ..*input
            };
            self.step_player(&input, mount, world);
            return true;
        }
        let [dx, dy] = world_direction([x, y], input.yaw);
        let turn = wrap_degrees(facing_towards(dx, dy) - self.state.facing);
        let most = gait.turn / STEPS_PER_TICK as f32;
        let facing = wrap_degrees(self.state.facing + turn.clamp(-most, most));
        // Slow while the head is still on its way round.
        let slowdown = turn.to_radians().cos().max(0.35);
        self.state.facing = facing;
        let (sin, cos) = facing.to_radians().sin_cos();
        let ahead = [sin, -cos];
        let is_free = input.fly || !self.is_shore(ahead, mount, world);
        let [x, y] = if is_free {
            local_force(ahead.map(|d| d * strength), input.yaw)
        } else {
            [0.0; 2]
        };
        let input = MoveInput {
            force: [x, y, up],
            jump: false,
            pace: (gait.pace * slowdown * FULL_SPEED + PACE_LOSS) / PACE_GAIN,
            ..*input
        };
        self.advance(&input, mount, world);
        is_free
    }

    /// Whether somebody on the ground would be in deep water a step ahead. Those who are in it
    /// already may walk out.
    fn is_shore(&self, [dx, dy]: [f32; 2], mount: Mount, world: &StepWorld) -> bool {
        let [x, y, z] = self.state.pos;
        let is_on_ground = |s: Support| s.source == SupportSource::Terrain;
        let deepest = world.water - height(mount) * WADING;
        let reach = radius(mount);
        let ahead = world.map.terrain_height(x + dx * reach, y + dy * reach);
        z > deepest
            && self.support.is_some_and(is_on_ground)
            && ahead.is_none_or(|ground| ground < deepest)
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

    pub fn is_on_skis(&self, input: &MoveInput, mount: Mount) -> bool {
        input.uses_skis(mount, self.depth)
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
            && if self.is_on_skis(input, mount) {
                state.is_held_by_snow()
            } else {
                state.vel.iter().all(|v| v.abs() <= 2.0)
            }
            // As in C++ this never holds for a yaw beyond 180 degrees. Such players only cost time.
            && (input.yaw - state.yaw).abs() <= 0.01
            && state.is_grounded()
            && self.depth <= 0.1
            && self.support.is_some_and(is_supported)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Flat, Hill};
    use super::super::{Block, SupportSource};
    use super::*;
    use crate::catalog::{self, CUBE, item_id};
    use crate::server::blocks::placed;
    use crate::structures::id;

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

    /// Level up to y = 0, then half as high as it is long.
    const HILL: Hill = Hill(|y| 100 + 8 * y.clamp(0, 400) as u16);

    fn skiing(ahead: f32) -> MoveInput {
        MoveInput {
            ski: true,
            ..walking(ahead)
        }
    }

    fn on<'a>(map: &'a Hill) -> StepWorld<'a> {
        StepWorld { map, ..world(&[]) }
    }

    fn ski(skier: &mut Actor, steps: usize, ahead: f32, world: &StepWorld) {
        for _ in 0..steps {
            skier.step_player(&skiing(ahead), Mount::None, world);
        }
    }

    #[test]
    fn skis_glide_on_where_walkers_stop() {
        let way_after = |input: fn(f32) -> MoveInput| {
            let mut player = standing();
            for _ in 0..80 {
                player.step_player(&input(1.0), Mount::None, &world(&[]));
            }
            let speed = player.state.vel[1];
            let from = player.state.pos[1];
            for _ in 0..500 {
                player.step_player(&input(0.0), Mount::None, &world(&[]));
            }
            assert_eq!(player.state.vel, [0.0; 3]);
            assert!(
                !player.step_player(&input(0.0), Mount::None, &world(&[])),
                "at rest"
            );
            (speed, player.state.pos[1] - from)
        };
        let (walk, stop) = way_after(walking);
        let (push, glide) = way_after(skiing);
        assert!((push - walk).abs() < 1.0, "{push} {walk}");
        assert!(stop < 3.0 && glide > 5.0 * stop, "{glide} {stop}");
    }

    #[test]
    fn skis_stay_on_the_ground_of_a_hill_and_get_faster_downhill() {
        let world = on(&HILL);
        let start = [0.5, 300.5, 100.0 + 8.0 * 300.5];
        let mut skier = Actor::standing(start);
        // The first step finds the slope, and nobody has to push.
        ski(&mut skier, 200, 0.0, &world);
        assert!(skier.state.vel[1] < -10.0, "{:?}", skier.state);
        for _ in 0..100 {
            ski(&mut skier, 1, 0.0, &world);
            let [x, y, z] = skier.state.pos;
            let ground = world.map.terrain_height(x, y).unwrap();
            assert!((-0.5..4.0).contains(&(z - ground)), "{z} over {ground}");
            assert!(skier.state.is_grounded());
        }
        // The level ground ends the ride.
        ski(&mut skier, 1500, 0.0, &world);
        assert_eq!(skier.state.vel, [0.0; 3]);
        assert!(skier.state.pos[1] < -10.0);

        // Up again is slower than on level ground, but it works.
        let mut skier = Actor::standing(start);
        skier.state.facing = 180.0;
        ski(&mut skier, 100, 1.0, &world);
        assert!(
            (2.5..6.0).contains(&skier.state.vel[1]),
            "{:?}",
            skier.state
        );
    }

    #[test]
    fn skis_do_not_go_through_walls_and_go_with_no_mount_and_not_in_water() {
        let wall: Vec<_> = (-3..=3)
            .map(|i| standing_block(id("tall_yy_block"), [i as f32 * 4.0, 30.0, GROUND], 0))
            .collect();
        let world = world(&wall);
        let mut skier = standing();
        ski(&mut skier, 400, 1.0, &world);
        assert!(
            (20.0..30.0).contains(&skier.state.pos[1]),
            "{:?}",
            skier.state
        );
        assert!((skier.state.pos[2] - GROUND).abs() < 1.0);

        let input = skiing(1.0);
        assert!(standing().is_on_skis(&input, Mount::None));
        assert!(!standing().is_on_skis(&input, Mount::Wolf));
        let mut swimmer = standing();
        swimmer.depth = 0.5;
        assert!(!swimmer.is_on_skis(&input, Mount::None));
        let mut rider = standing();
        let mut walker = standing();
        for _ in 0..50 {
            rider.step_player(&input, Mount::Wolf, &world);
            walker.step_player(&walking(1.0), Mount::Wolf, &world);
        }
        assert_eq!(rider, walker);
    }

    #[test]
    fn skiers_jump_and_keep_their_speed_in_the_air() {
        let mut skier = standing();
        ski(&mut skier, 80, 1.0, &world(&[]));
        let speed = skier.state.vel[1];
        let jump = MoveInput {
            jump: true,
            ..skiing(0.0)
        };
        skier.step_player(&jump, Mount::None, &world(&[]));
        let mut highest = 0.0f32;
        while !skier.state.is_grounded() {
            ski(&mut skier, 1, -1.0, &world(&[]));
            highest = highest.max(skier.state.pos[2] - GROUND);
        }
        assert!(highest > 20.0, "{highest}");
        assert!(skier.state.vel[1] > 0.8 * speed, "{:?}", skier.state);
        assert_eq!(skier.state.facing, 180.0);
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
        let idle = MoveInput::default();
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
    fn whoever_is_below_the_ground_comes_back_unless_something_carries_them() {
        let floor = [Block {
            item_id: 7,
            pos: [0.0, 0.0, 60.0],
            half_extent: 4.0,
            height: 10.0,
            parts: CUBE,
            turn: 0,
        }];
        // Deep down, in the water, and up to the middle in the ground.
        for z in [-500.0, 55.0, 260.0] {
            for is_npc in [false, true] {
                let end = |blocks: &[Block], z| {
                    let world = StepWorld {
                        map: &Flat(300),
                        ..world(blocks)
                    };
                    let mut actor = Actor::standing([0.0, 0.0, z]);
                    for _ in 0..100 {
                        if is_npc {
                            actor.step_npc([0.01, 0.0], 0.0, false, Mount::None, &world);
                        } else {
                            actor.step_player(&walking(0.1), Mount::None, &world);
                        }
                    }
                    actor.state.pos[2]
                };
                assert!((end(&[], z) - 300.0).abs() < 1.0, "from {z}");
                assert!((end(&floor, 80.0) - 70.0).abs() < 1.0, "in a cave");
            }
        }
    }

    #[test]
    fn low_blocks_are_stepped_on_and_high_ones_are_walls() {
        let block = |height| Block {
            item_id: 7,
            pos: [0.0, 8.0, GROUND],
            half_extent: 4.0,
            height,
            parts: CUBE,
            turn: 0,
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

    fn standing_block(id: u16, pos: [f32; 3], turn: u8) -> Block {
        let kind = catalog::item(id).unwrap().block.as_ref().unwrap();
        placed(kind, id, pos, turn)
    }

    /// Walks from `start` towards `[x, y]` on the map. Returns the heights above the ground on
    /// the way and where it ended.
    fn walk(start: [f32; 3], [x, y]: [f32; 2], blocks: &[Block]) -> (Vec<f32>, [f32; 3]) {
        let mut player = Actor::standing(start);
        let input = MoveInput {
            force: [x, y, 0.0],
            ..Default::default()
        };
        let mut heights = Vec::new();
        for _ in 0..40 {
            player.step_player(&input, Mount::None, &world(blocks));
            heights.push(player.state.pos[2] - GROUND);
        }
        (heights, player.state.pos)
    }

    #[test]
    fn steps_lead_up_and_down_in_all_four_directions() {
        let ahead = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
        for (turn, [x, y]) in ahead.into_iter().enumerate() {
            let at = |distance: f32, z| [x * distance, y * distance, GROUND + z];
            // Beyond the steps are two tall blocks to walk on.
            let blocks = [
                standing_block(item_id::STEPS, at(8.0, 0.0), turn as u8),
                standing_block(item_id::TALL_BLOCK, at(16.0, 0.0), 0),
                standing_block(item_id::TALL_BLOCK, at(24.0, 0.0), 0),
            ];
            // Where on their way they meet a tread makes a difference.
            for start in (0..20).map(|i| i as f32 * 0.02) {
                let (up, end) = walk(at(start, 0.0), [x, y], &blocks);
                let is_step = |z: &[f32]| (-0.1..=21.0).contains(&(z[1] - z[0]));
                assert!(up.windows(2).all(is_step), "turn {turn}: {up:?}");
                assert!(end[2] - GROUND > 39.0, "turn {turn}: {end:?}");

                let (down, end) = walk(at(20.0 - start, 40.0), [-x, -y], &blocks);
                let is_step = |z: &[f32]| (-10.1..=0.1).contains(&(z[1] - z[0]));
                assert!(down.windows(2).all(is_step), "turn {turn}: {down:?}");
                assert!(end[2] - GROUND < 1.0, "turn {turn}: {end:?}");
                assert!(end[0] * x + end[1] * y < 4.0, "turn {turn}: {end:?}");
            }
        }
    }

    #[test]
    fn steps_are_a_wall_from_behind_and_beside_the_top() {
        let steps = [standing_block(item_id::STEPS, [0.0, 0.0, GROUND], 1)];
        for (start, ahead) in [
            ([10.0, 0.0], [-1.0, 0.0]),
            ([3.5, 10.0], [0.0, -1.0]),
            ([3.5, -10.0], [0.0, 1.0]),
        ] {
            let (heights, end) = walk([start[0], start[1], GROUND], ahead, &steps);
            assert!(heights.iter().all(|z| *z < 1.0), "{start:?}: {heights:?}");
            assert!(end[0].abs().max(end[1].abs()) > 5.0, "{start:?}: {end:?}");
        }
        // The lowest tread can be entered from the side.
        let (heights, _) = walk([-3.5, 10.0, GROUND], [0.0, -1.0], &steps);
        let highest = heights.iter().copied().fold(0.0, f32::max);
        assert!((9.0..21.0).contains(&highest), "{heights:?}");
    }

    #[test]
    fn a_pillar_blocks_with_its_shaft_and_not_below_its_top() {
        let pillar = [standing_block(item_id::PILLAR, [0.0, 10.0, GROUND], 0)];
        let (heights, end) = walk([0.0, 0.0, GROUND], [0.0, 1.0], &pillar);
        assert!(heights.iter().all(|z| *z < 1.0), "{heights:?}");
        assert!((7.0..8.0).contains(&end[1]), "{end:?}");

        let (heights, end) = walk([2.5, 0.0, GROUND], [0.0, 1.0], &pillar);
        assert!(heights.iter().all(|z| *z < 1.0), "{heights:?}");
        assert!(end[1] > 12.0 && (end[0] - 2.5).abs() < 0.01, "{end:?}");
    }

    /// Lets characters walk to and over blocks from all sides, without a jump. Nobody may rise
    /// above `highest`, the highest top to which steps of 24 lead.
    fn rises_no_higher_than(highest: f32, blocks: &[(u16, [f32; 3])]) {
        let blocks: Vec<_> = (0u16..)
            .zip(blocks)
            .map(|(index, &(id, [x, y, z]))| Block {
                item_id: index,
                ..standing_block(id, [x, y, GROUND + z], 0)
            })
            .collect();
        let world = world(&blocks);
        let mut worst = (0.0f32, String::new());
        for angle in (0..360).step_by(15) {
            let (sin, cos) = (angle as f32).to_radians().sin_cos();
            for beside in [-5.3, -4.0, -1.7, 0.0, 2.9, 4.6] {
                // Where in a step they meet the block makes a difference.
                let away = 13.0 + (angle as f32 * 0.37 + beside).rem_euclid(0.5);
                let start = [
                    -cos * away - sin * beside,
                    -sin * away + cos * beside,
                    GROUND,
                ];
                for (speed, mount, is_npc) in [
                    (1.0, Mount::None, false),
                    (0.5, Mount::None, false),
                    (1.0, Mount::Wolf, false),
                    (0.5, Mount::None, true),
                ] {
                    let force = [cos * speed, sin * speed];
                    let mut actor = Actor::standing(start);
                    for step in 0..90 {
                        if is_npc {
                            actor.step_npc(force, 0.0, false, mount, &world);
                        } else {
                            let force = [force[0], force[1], 0.0];
                            let input = MoveInput {
                                force,
                                ..Default::default()
                            };
                            actor.step_player(&input, mount, &world);
                        }
                        let z = actor.state.pos[2] - GROUND;
                        if z > worst.0 {
                            let way = format!(
                                "{angle} degrees, {beside} beside, {away} away, force {speed}, \
                                     {mount:?}, npc {is_npc}, step {step}, at {:?}",
                                actor.state.pos
                            );
                            worst = (z, way);
                        }
                    }
                }
            }
        }
        assert!(
            worst.0 <= highest + 0.3,
            "{} instead of {highest}: {}",
            worst.0,
            worst.1
        );
    }

    #[test]
    fn nobody_is_thrown_up_by_a_low_block() {
        rises_no_higher_than(16.0, &[(item_id::BLOCK, [0.0; 3])]);
    }

    #[test]
    fn nobody_is_thrown_up_by_a_tall_block() {
        rises_no_higher_than(0.0, &[(item_id::TALL_BLOCK, [0.0; 3])]);
    }

    #[test]
    fn nobody_is_thrown_up_between_two_blocks() {
        let beside = |a, b| [(a, [-4.0, 0.0, 0.0]), (b, [4.0, 0.0, 0.0])];
        rises_no_higher_than(16.0, &beside(item_id::BLOCK, item_id::BLOCK));
        rises_no_higher_than(0.0, &beside(item_id::TALL_BLOCK, item_id::TALL_BLOCK));
        rises_no_higher_than(40.0, &beside(item_id::BLOCK, item_id::TALL_BLOCK));
    }

    #[test]
    fn nobody_climbs_up_the_side_of_a_stack() {
        for (low, high) in [
            (item_id::BLOCK, item_id::BLOCK),
            (item_id::BLOCK, item_id::TALL_BLOCK),
            (item_id::TALL_BLOCK, item_id::BLOCK),
        ] {
            let z = if low == item_id::BLOCK { 16.0 } else { 40.0 };
            rises_no_higher_than(0.0, &[(low, [0.0; 3]), (high, [0.0, 0.0, z])]);
        }
    }

    #[test]
    fn nobody_rises_on_the_way_down() {
        // Three low blocks on each other are 32 higher than the one beside them.
        let stack = [0.0, 16.0, 32.0].map(|z| (item_id::BLOCK, [4.0, 0.0, z]));
        let [a, b, c] = stack;
        rises_no_higher_than(16.0, &[(item_id::BLOCK, [-4.0, 0.0, 0.0]), a, b, c]);
    }

    #[test]
    fn a_low_block_leads_onto_a_stack() {
        let blocks = [[-4.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 16.0]];
        rises_no_higher_than(32.0, &blocks.map(|pos| (item_id::BLOCK, pos)));
    }

    #[test]
    fn nobody_is_thrown_up_by_steps_and_pillars() {
        rises_no_higher_than(40.0, &[(item_id::STEPS, [0.0; 3])]);
        rises_no_higher_than(0.0, &[(item_id::PILLAR, [0.0; 3])]);
    }

    #[test]
    fn nobody_is_thrown_up_by_walls_doorways_and_slabs() {
        rises_no_higher_than(0.0, &[(id("yy_wall"), [0.0; 3])]);
        rises_no_higher_than(0.0, &[(id("yy_doorway"), [0.0; 3])]);
        rises_no_higher_than(16.0, &[(id("yy_slab"), [0.0; 3])]);
        // A slab on two pillars, and a corner of two walls at a pillar.
        let pillar = |x| (item_id::PILLAR, [x, 0.0, 0.0]);
        let roof = [
            pillar(-3.0),
            pillar(3.0),
            (id("yy_slab"), [0.0, 0.0, 128.0]),
        ];
        rises_no_higher_than(0.0, &roof);
        rises_no_higher_than(0.0, &[pillar(-3.0), (id("yy_wall"), [3.0, 0.0, 0.0])]);
    }

    /// Lets somebody walk, and jump all the time if `jump`. Returns the way.
    fn trip(
        start: [f32; 3],
        [x, y]: [f32; 2],
        jump: bool,
        mount: Mount,
        blocks: &[Block],
    ) -> Vec<[f32; 3]> {
        let mut player = Actor::standing(start);
        let input = MoveInput {
            force: [x, y, 0.0],
            jump,
            ..Default::default()
        };
        let mut way = Vec::new();
        for _ in 0..120 {
            player.step_player(&input, mount, &world(blocks));
            way.push(player.state.pos);
        }
        way
    }

    /// A direction and the one to its left.
    const TURNS: [[[f32; 2]; 2]; 4] = [
        [[0.0, -1.0], [1.0, 0.0]],
        [[1.0, 0.0], [0.0, 1.0]],
        [[0.0, 1.0], [-1.0, 0.0]],
        [[-1.0, 0.0], [0.0, -1.0]],
    ];

    #[test]
    fn nobody_gets_through_or_over_a_wall() {
        for (turn, [ahead, left]) in TURNS.into_iter().enumerate() {
            let at = |far: f32, beside: f32, z| {
                let [x, y] = [0, 1].map(|i| ahead[i] * far + left[i] * beside);
                [x, y, GROUND + z]
            };
            // Two walls, a pillar and one more.
            let wall = |beside| standing_block(id("yy_wall"), at(10.0, beside, 0.0), turn as u8);
            let pillar = standing_block(item_id::PILLAR, at(10.0, 6.0, 0.0), 0);
            let row = [wall(-8.0), wall(0.0), pillar, wall(12.0)];
            for beside in (-19..=31).map(|i| i as f32 * 0.5) {
                for (jump, mount) in [
                    (false, Mount::None),
                    (true, Mount::None),
                    (false, Mount::Wolf),
                    (true, Mount::Wolf),
                ] {
                    for way in [
                        trip(at(0.0, beside, 0.0), ahead, jump, mount, &row),
                        trip(at(20.0, beside, 0.0), ahead.map(|v| -v), jump, mount, &row),
                    ] {
                        let far = |pos: [f32; 3]| pos[0] * ahead[0] + pos[1] * ahead[1] - 10.0;
                        let (first, last) = (far(way[0]), far(way[119]));
                        assert!(
                            first * last > 0.0 && last.abs() > 1.5,
                            "turn {turn}, {beside} beside, jump {jump}, {mount:?}: {last}"
                        );
                        let highest = way.iter().map(|pos| pos[2] - GROUND).fold(0.0, f32::max);
                        assert!(highest < 127.0, "{highest}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_doorway_lets_people_and_riders_through() {
        for (turn, [ahead, left]) in TURNS.into_iter().enumerate() {
            let at = |far: f32, beside: f32| {
                let [x, y] = [0, 1].map(|i| ahead[i] * far + left[i] * beside);
                [x, y, GROUND]
            };
            let door = [standing_block(id("yy_doorway"), at(10.0, 0.0), turn as u8)];
            let far = |pos: [f32; 3]| pos[0] * ahead[0] + pos[1] * ahead[1];
            for (beside, jump, mount, passes) in [
                (0.0, false, Mount::None, true),
                (1.0, false, Mount::None, true),
                (-1.0, false, Mount::None, true),
                (0.0, true, Mount::None, true),
                // Against a post.
                (3.2, false, Mount::None, false),
                (-3.2, false, Mount::None, false),
                (0.0, false, Mount::Wolf, true),
                (1.0, false, Mount::Wolf, true),
                (-1.0, false, Mount::Wolf, true),
                (0.0, true, Mount::Wolf, true),
                (0.0, false, Mount::Bee, true),
                (1.0, false, Mount::Bee, true),
                (3.2, false, Mount::Wolf, false),
            ] {
                for (start, ahead) in [(0.0, ahead), (20.0, ahead.map(|v| -v))] {
                    let way = trip(at(start, beside), ahead, jump, mount, &door);
                    let is_through = (far(way[119]) - 10.0) * (start - 10.0) < 0.0;
                    let what = format!("turn {turn}, {beside} beside, jump {jump}, {mount:?}");
                    assert_eq!(is_through, passes, "{what}: {:?}", way[119]);
                    let highest = way.iter().map(|pos| pos[2] - GROUND).fold(0.0, f32::max);
                    assert!(
                        highest < if jump { 127.0 } else { 1.0 },
                        "{what}: {highest}"
                    );
                }
            }
        }
    }

    /// The highest of the heights, in steps of 4, of a cube onto which a player can jump.
    fn jump_reach(mount: Mount) -> f32 {
        let reaches = |height: f32| {
            let cube = Block {
                item_id: 7,
                pos: [0.0, 14.0, GROUND],
                half_extent: 8.0,
                height,
                parts: CUBE,
                turn: 0,
            };
            (0..20).any(|start| {
                let start = [0.0, start as f32 * 0.25 - 4.0, GROUND];
                let way = trip(start, [0.0, 1.0], true, mount, &[cube]);
                way.iter().any(|pos| {
                    (pos[2] - GROUND - height).abs() < 1.0 && (8.0..20.0).contains(&pos[1])
                })
            })
        };
        let heights = (4..=40).map(|i| i as f32 * 4.0);
        heights
            .filter(|&height| reaches(height))
            .fold(0.0, f32::max)
    }

    #[test]
    fn players_jump_onto_low_walls_but_not_onto_high_ones() {
        assert_eq!([Mount::None, Mount::Wolf].map(jump_reach), [88.0; 2]);
    }

    #[test]
    fn a_bridge_of_slabs_carries_and_can_be_passed_below() {
        // Three pillars, 12 apart, carry four slabs.
        let pillars =
            [0.0, 12.0, 24.0].map(|x| standing_block(item_id::PILLAR, [x, 0.0, GROUND], 0));
        let slabs = [0.0, 8.0, 16.0, 24.0]
            .map(|x| standing_block(id("yy_slab"), [x, 0.0, GROUND + 128.0], 0));
        let bridge = [&pillars[..], &slabs[..]].concat();
        for mount in [Mount::None, Mount::Wolf] {
            let start = [-2.0, 0.0, GROUND + 144.0];
            let way = trip(start, [1.0, 0.0], false, mount, &bridge);
            let on_top = way.iter().take_while(|pos| pos[0] < 27.9);
            assert!(way[119][0] > 27.9, "{mount:?}: {:?}", way[119]);
            for pos in on_top {
                assert!((pos[2] - GROUND - 144.0).abs() < 1.0, "{mount:?}: {pos:?}");
            }
        }
        // Between the pillars, and below the slabs.
        let below = trip(
            [6.0, -10.0, GROUND],
            [0.0, 1.0],
            false,
            Mount::None,
            &bridge,
        );
        assert!(below[119][1] > 10.0, "{:?}", below[119]);
        assert!(below.iter().all(|pos| pos[2] - GROUND < 1.0));
        for mount in [Mount::Wolf, Mount::Bee] {
            let below = trip([6.0, -10.0, GROUND], [0.0, 1.0], false, mount, &bridge);
            assert!(below[119][1] > 10.0, "{mount:?}: {:?}", below[119]);
        }
    }

    #[test]
    fn riders_pass_below_the_tops_of_pillars() {
        // The shafts leave 6 units, the tops only 4, and a slab lies on them.
        let pillar = |x| standing_block(item_id::PILLAR, [x, 0.0, GROUND], 0);
        let slab = standing_block(id("yy_slab"), [0.0, 0.0, GROUND + 128.0], 0);
        let gate = [pillar(-4.0), pillar(4.0), slab];
        for mount in [Mount::None, Mount::Wolf, Mount::Bee] {
            for x in [-0.8, 0.0, 0.8] {
                let way = trip([x, -10.0, GROUND], [0.0, 1.0], false, mount, &gate);
                assert!(way[119][1] > 10.0, "{mount:?} at {x}: {:?}", way[119]);
                assert!(way.iter().all(|pos| pos[2] - GROUND < 1.0), "{mount:?}");
            }
        }
    }

    #[test]
    fn nobody_flies_up_beside_a_block_by_jumping_all_the_time() {
        let highest = |mount, start: [f32; 2], force, blocks: &[Block]| {
            let way = trip([start[0], start[1], GROUND], force, true, mount, blocks);
            way.iter().map(|pos| pos[2] - GROUND).fold(0.0, f32::max)
        };
        for mount in [Mount::None, Mount::Wolf] {
            let jump = highest(mount, [0.0; 2], [0.0, 1.0], &[]);
            for structure in catalog::STRUCTURES.iter() {
                let block = structure.block();
                let top = if block.height < 88.0 {
                    block.height
                } else {
                    0.0
                };
                let blocks = [standing_block(structure.item.id, [0.0, 0.0, GROUND], 0)];
                for start in 0..24 {
                    let start = start as f32 * 0.25 - 12.0;
                    let height = highest(mount, [0.7, start], [0.0, 1.0], &blocks);
                    assert!(
                        height < top + jump + 2.0,
                        "{} from {start}, {mount:?}: {height}, a jump is {jump}",
                        structure.item.slug
                    );
                }
            }
        }
    }

    #[test]
    fn three_flights_of_steps_lead_to_a_floor_on_pillars() {
        let steps = |x, z| standing_block(item_id::STEPS, [x, 0.0, GROUND + z], 1);
        let tall = |x, z| standing_block(item_id::TALL_BLOCK, [x, 0.0, GROUND + z], 0);
        let slab = |x| standing_block(id("yy_slab"), [x, 0.0, GROUND + 128.0], 0);
        let stairs = [
            steps(8.0, 0.0),
            tall(16.0, 0.0),
            steps(16.0, 40.0),
            tall(24.0, 0.0),
            tall(24.0, 40.0),
            steps(24.0, 80.0),
            standing_block(item_id::PILLAR, [30.0, 0.0, GROUND], 0),
            slab(32.0),
            slab(40.0),
        ];
        let up = trip([0.0, 0.0, GROUND], [1.0, 0.0], false, Mount::None, &stairs);
        let top = up.iter().find(|pos| pos[0] > 38.0).expect("up there");
        assert!((top[2] - GROUND - 144.0).abs() < 1.0, "{top:?}");
    }

    #[test]
    fn npcs_walk_up_steps() {
        let steps = [standing_block(item_id::STEPS, [8.0, 0.0, GROUND], 1)];
        let mut npc = standing();
        let mut highest = 0.0f32;
        for _ in 0..120 {
            npc.step_npc([1.0, 0.0], 90.0, false, Mount::None, &world(&steps));
            highest = highest.max(npc.state.pos[2] - GROUND);
        }
        assert!(highest > 39.0, "{highest} at {:?}", npc.state.pos);
    }
}
