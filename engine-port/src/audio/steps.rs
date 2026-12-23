//! Footsteps, jumps and landings of the player's own character, heard from its
//! movement. Port of the sounds in `Animate` (physics.cpp).

use super::{FULL_VOLUME, Foot, Sound, SoundCue, Surface};

/// The walk counter goes around once in two steps.
const CYCLE: i32 = 8 * 1024;
const PHASE: i32 = 3 * 1024;
/// Where in the cycle the feet touch the ground.
const FOOTFALLS: [(i32, Foot); 2] = [(2048, Foot::Right), (3 * 2048, Foot::Left)];

/// What happened in one step of the movement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepOutcome {
    /// The walk counter before and after, negative while standing.
    pub walked: [i32; 2],
    /// Horizontal speed in the units of the physics.
    pub speed: f32,
    /// Share of the body that is under water.
    pub depth: f32,
    /// On the ground, if only until the jump.
    pub grounded: bool,
    pub landed: bool,
    pub jumped: bool,
    pub surface: Surface,
}

/// The sounds of one step of the movement.
pub fn step_sounds(step: &StepOutcome) -> impl Iterator<Item = SoundCue> + use<> {
    let surface = step.surface;
    let footstep = footstep(step).map(|(foot, volume)| SoundCue {
        sound: Sound::Step { foot, surface },
        volume,
    });
    let jump = step.jumped.then_some(SoundCue {
        sound: Sound::Jump,
        volume: FULL_VOLUME,
    });
    footstep.into_iter().chain(jump)
}

fn footstep(step: &StepOutcome) -> Option<(Foot, u16)> {
    if step.landed {
        return Some((Foot::Next, FULL_VOLUME));
    }
    let [from, to] = step.walked;
    if to < 0 || (step.depth <= 0.5 && !step.grounded) {
        return None;
    }
    // Whoever starts to walk starts at 0.
    let [from, to] = [from.max(0), to].map(|walked| walked.wrapping_add(PHASE) & (CYCLE - 1));
    let (_, foot) = FOOTFALLS
        .into_iter()
        .find(|&(footfall, _)| from < footfall && to >= footfall)?;
    let volume = (FULL_VOLUME as f32 * (step.speed + 1.0).log10()) as u16;
    Some((foot, volume))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(from: i32, to: i32) -> StepOutcome {
        StepOutcome {
            walked: [from, to],
            speed: 5.0,
            grounded: true,
            surface: Surface::Wood,
            ..Default::default()
        }
    }

    fn step(foot: Foot, volume: u16) -> SoundCue {
        SoundCue {
            sound: Sound::Step {
                foot,
                surface: Surface::Wood,
            },
            volume,
        }
    }

    #[test]
    fn both_feet_step_once_per_cycle() {
        let cues: Vec<_> = (0..2 * CYCLE)
            .step_by(256)
            .flat_map(|walked| step_sounds(&walk(walked, walked + 256)))
            .collect();
        let volume = (65535.0 * 6f32.log10()) as u16;
        let [left, right] = [Foot::Left, Foot::Right].map(|foot| step(foot, volume));
        assert_eq!(cues, [left, right, left, right]);
    }

    #[test]
    fn landing_and_jumping_are_loud() {
        let landing = StepOutcome {
            landed: true,
            jumped: true,
            ..walk(-1, -1)
        };
        let cues: Vec<_> = step_sounds(&landing).collect();
        let jump = SoundCue {
            sound: Sound::Jump,
            volume: FULL_VOLUME,
        };
        assert_eq!(cues, [step(Foot::Next, FULL_VOLUME), jump]);
    }

    #[test]
    fn nobody_steps_in_the_air_but_swimmers_do() {
        let mut outcome = walk(3000, 3100);
        outcome.grounded = false;
        assert_eq!(step_sounds(&outcome).count(), 0);
        outcome.depth = 0.6;
        assert_eq!(step_sounds(&outcome).count(), 1);
    }
}
