//! Animation timing: frame advance per action type.
//!
//! Port of C++ game.cpp animation constants and frame computation.
//! Uses Model B (frame counter) for deterministic tests and Bevy fixed timestep.

use bevy::prelude::*;

use super::state_machine::ActionState;

// --- Timing constants (all u64, microseconds per frame) ---

/// Microseconds per frame for Stand-up animation.
pub const STAND_US_PER_FRAME: u64 = 30_000;

/// Microseconds per frame for Fall animation.
pub const FALL_US_PER_FRAME: u64 = 30_000;

/// Microseconds per frame for Attack animation.
pub const ATTACK_US_PER_FRAME: u64 = 20_000;

/// Microseconds per frame for Block animation.
pub const BLOCK_US_PER_FRAME: u64 = 30_000;

// --- Step animation constants ---

/// Divisor for converting player_stp to walk frame index.
pub const STEP_DIVISOR: i32 = 1024;

/// Mask for step counter (8*1024 - 1 = 8191). Used for FRAME EXTRACTION only.
/// R19-M05: player_stp increment in physics uses 0x7FFFFFFF (sign-bit mask), NOT this.
pub const STEP_MASK: i32 = 8 * 1024 - 1;

/// Offset added to player_stp before masking for walk frame.
pub const STEP_OFFSET: i32 = 3 * 1024;

// --- Frame count constants ---

/// Number of frames in the attack animation (160ms total at 20ms/frame).
pub const ATTACK_FRAME_COUNT: u32 = 8;

/// Number of frames in the stand-up animation (150ms total at 30ms/frame).
pub const STAND_FRAME_COUNT: u32 = 5;

/// Animation state component: frame counter model (Model B).
///
/// No `action_start_us`, no `Instant::now()`. Frame counting is deterministic
/// and aligns with Bevy's fixed timestep.
#[derive(Component, Default, Clone, Debug)]
pub struct AnimationState {
    /// Current frame index for the active animation.
    pub frame_index: u32,
    /// Whole frames shown since the action began.
    pub elapsed_frames: u32,
    /// Time since the action began.
    pub elapsed_us: u64,
    /// The action being shown.
    pub action: ActionState,
}

impl AnimationState {
    /// Advance the animation of `action` by `delta_us`, from the start if the action
    /// is new. Walking follows `player_stp`, the distance walked, instead of time.
    pub fn advance(&mut self, action: ActionState, player_stp: i32, delta_us: u64) {
        if action != self.action {
            // Standing up continues a fall where it is, and the other way around.
            let frames_done = match (self.action, action) {
                (ActionState::Fall, ActionState::Stand) => self.frame_index,
                (ActionState::Stand, ActionState::Fall) => STAND_FRAME_COUNT - 1 - self.frame_index,
                _ => 0,
            };
            *self = Self {
                action,
                elapsed_us: frames_done as u64 * STAND_US_PER_FRAME,
                ..Self::default()
            };
        }
        self.elapsed_us += delta_us;
        let us_per_frame = match action {
            ActionState::None => {
                self.elapsed_us = 0;
                self.elapsed_frames = 0;
                self.frame_index = (player_stp.max(0) & STEP_MASK) as u32 / STEP_DIVISOR as u32;
                return;
            }
            ActionState::Dead => return,
            ActionState::Attack => ATTACK_US_PER_FRAME,
            ActionState::Block => BLOCK_US_PER_FRAME,
            ActionState::Fall => FALL_US_PER_FRAME,
            ActionState::Stand => STAND_US_PER_FRAME,
        };
        self.elapsed_frames = (self.elapsed_us / us_per_frame) as u32;
        self.frame_index = match action {
            ActionState::Attack => self.elapsed_frames.min(ATTACK_FRAME_COUNT - 1),
            // Falling is standing up in reverse.
            ActionState::Fall => (STAND_FRAME_COUNT - 1).saturating_sub(self.elapsed_frames),
            ActionState::Stand => self.elapsed_frames.min(STAND_FRAME_COUNT - 1),
            _ => self.elapsed_frames,
        };
    }

    /// Whether the attack animation has completed.
    pub fn is_attack_complete(&self) -> bool {
        self.elapsed_frames >= ATTACK_FRAME_COUNT
    }

    /// Whether the stand-up animation has completed.
    pub fn is_stand_complete(&self) -> bool {
        self.elapsed_frames >= STAND_FRAME_COUNT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idle_frame_zero() {
        let mut anim = AnimationState::default();
        anim.advance(ActionState::None, -1, 16_000);
        assert_eq!(anim.frame_index, 0);
    }

    #[test]
    fn walking_follows_the_distance_walked() {
        let mut anim = AnimationState::default();
        for (player_stp, frame) in [(0, 0), (1023, 0), (3 * 1024, 3), (9 * 1024, 1)] {
            anim.advance(ActionState::None, player_stp, 16_000);
            assert_eq!(anim.frame_index, frame);
        }
    }

    #[test]
    fn short_updates_add_up() {
        let mut anim = AnimationState::default();
        for _ in 0..12 {
            anim.advance(ActionState::Attack, -1, 5_000);
        }
        assert_eq!(anim.frame_index, 3);
    }

    #[test]
    fn a_new_action_starts_over_but_standing_up_continues_a_fall() {
        let mut anim = AnimationState::default();
        anim.advance(ActionState::Attack, -1, 100_000);
        anim.advance(ActionState::Block, -1, 0);
        assert_eq!(anim.elapsed_frames, 0);

        anim.advance(ActionState::Fall, -1, 60_000);
        assert_eq!(anim.frame_index, 2);
        anim.advance(ActionState::Stand, -1, 30_000);
        assert_eq!(anim.frame_index, 3);
        anim.advance(ActionState::Fall, -1, 30_000);
        assert_eq!(anim.frame_index, 2);
        anim.advance(ActionState::Dead, -1, 30_000);
        assert_eq!(anim.frame_index, 0);
    }

    #[test]
    fn test_attack_frame_advance() {
        let mut anim = AnimationState::default();
        // 20_000us per frame; feed 60_000us = 3 frames
        anim.advance(ActionState::Attack, -1, 60_000);
        assert_eq!(anim.frame_index, 3);
        assert_eq!(anim.elapsed_frames, 3);
    }

    #[test]
    fn test_attack_frame_capped() {
        let mut anim = AnimationState::default();
        // Feed enough for 12 frames (240_000us at 20_000/frame)
        anim.advance(ActionState::Attack, -1, 240_000);
        assert_eq!(anim.frame_index, ATTACK_FRAME_COUNT - 1);
    }

    #[test]
    fn test_block_frame_advance() {
        let mut anim = AnimationState::default();
        anim.advance(ActionState::Block, -1, 90_000);
        assert_eq!(anim.frame_index, 3);
    }

    #[test]
    fn test_fall_frame_advance() {
        let mut anim = AnimationState::default();
        anim.advance(ActionState::Fall, -1, 90_000);
        assert_eq!(anim.frame_index, 1, "played backwards");
    }

    #[test]
    fn test_stand_frame_advance_capped() {
        let mut anim = AnimationState::default();
        // Feed enough for 10 frames = 300_000us, capped at STAND_FRAME_COUNT=5
        anim.advance(ActionState::Stand, -1, 300_000);
        assert_eq!(anim.frame_index, STAND_FRAME_COUNT - 1);
    }

    #[test]
    fn test_dead_frozen() {
        let mut anim = AnimationState::default();
        anim.advance(ActionState::Dead, -1, 1_000_000);
        assert_eq!(anim.frame_index, 0, "the dead lie still");
    }

    #[test]
    fn test_is_attack_complete() {
        let anim = AnimationState {
            frame_index: 8,
            elapsed_frames: 8,
            ..Default::default()
        };
        assert!(anim.is_attack_complete());
    }

    #[test]
    fn test_is_stand_complete() {
        let anim = AnimationState {
            frame_index: 5,
            elapsed_frames: 5,
            ..Default::default()
        };
        assert!(anim.is_stand_complete());
    }
}
