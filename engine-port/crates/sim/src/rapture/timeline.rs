//! What happens at each tick after a player's death.
//!
//! The server alone moves the body: its height arrives in the snapshots, and clients must not add
//! the lift again. Clients use the same function to find the ground and to place saucer and beam.

pub const FALL_TICKS: u32 = 30;
pub const DESCEND_TICKS: u32 = 24;
pub const BEAM_OPEN_TICKS: u32 = 12;
pub const LIFT_TICKS: u32 = 48;
pub const BEAM_CLOSE_TICKS: u32 = 9;
pub const DEPART_TICKS: u32 = 18;

pub const DESCEND_START: u32 = FALL_TICKS;
pub const BEAM_OPEN_START: u32 = DESCEND_START + DESCEND_TICKS;
pub const LIFT_START: u32 = BEAM_OPEN_START + BEAM_OPEN_TICKS;
pub const BEAM_CLOSE_START: u32 = LIFT_START + LIFT_TICKS;
pub const DEPART_START: u32 = BEAM_CLOSE_START + BEAM_CLOSE_TICKS;
pub const DONE_START: u32 = DEPART_START + DEPART_TICKS;

/// The respawn must come after the saucer has left.
pub const RESPAWN_TICKS: u32 = 180;
const _: () = assert!(DONE_START <= RESPAWN_TICKS);

/// World height the body rises.
pub const LIFT_HEIGHT: f32 = 72.0;
/// Height of the hovering saucer above the place of death.
pub const UFO_HOVER: f32 = 128.0;
/// How much higher the saucer is when out of sight.
pub const UFO_OFFSCREEN: f32 = 480.0;
/// The part of the lift after which the body starts to dissolve.
pub const DISSOLVE_START: f32 = 0.7;
const UFO_TICKS_PER_FRAME: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Phase {
    Fall,
    Descend,
    BeamOpen,
    Lift,
    BeamClose,
    Depart,
    /// Empty ground until the respawn.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub phase: Phase,
    /// Progress within the phase, 0 to 1.
    pub progress: f32,
    /// Height of the body above the place of death. Added by the server only.
    pub body_offset: f32,
    pub body_visible: bool,
    /// 0 solid, 1 gone.
    pub dissolve: f32,
    /// Height of the saucer above its hover height.
    pub ufo_offset: f32,
    pub ufo_visible: bool,
    /// 0 closed, 1 from hull to ground.
    pub beam_length: f32,
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn eval(ticks_since_death: u32) -> State {
    let t = ticks_since_death;
    let (phase, start, len) = match t {
        DONE_START.. => (Phase::Done, t, 0),
        DEPART_START.. => (Phase::Depart, DEPART_START, DEPART_TICKS),
        BEAM_CLOSE_START.. => (Phase::BeamClose, BEAM_CLOSE_START, BEAM_CLOSE_TICKS),
        LIFT_START.. => (Phase::Lift, LIFT_START, LIFT_TICKS),
        BEAM_OPEN_START.. => (Phase::BeamOpen, BEAM_OPEN_START, BEAM_OPEN_TICKS),
        DESCEND_START.. => (Phase::Descend, DESCEND_START, DESCEND_TICKS),
        _ => (Phase::Fall, 0, FALL_TICKS),
    };
    let progress = if len == 0 {
        1.0
    } else {
        ((t - start) as f32 / len as f32).clamp(0.0, 1.0)
    };

    let lift = match phase {
        Phase::Fall | Phase::Descend | Phase::BeamOpen => 0.0,
        Phase::Lift => progress,
        _ => 1.0,
    };
    let (ufo_offset, ufo_visible) = match phase {
        Phase::Fall | Phase::Done => (UFO_OFFSCREEN, false),
        Phase::Descend => {
            let left = 1.0 - progress;
            (UFO_OFFSCREEN * left * left, true)
        }
        Phase::Depart => (UFO_OFFSCREEN * progress * progress, true),
        _ => (0.0, true),
    };
    State {
        phase,
        progress,
        body_offset: LIFT_HEIGHT * smoothstep(lift),
        body_visible: phase < Phase::BeamClose,
        dissolve: ((lift - DISSOLVE_START) / (1.0 - DISSOLVE_START)).clamp(0.0, 1.0),
        ufo_offset,
        ufo_visible,
        beam_length: match phase {
            Phase::BeamOpen => progress,
            Phase::Lift => 1.0,
            Phase::BeamClose => 1.0 - progress,
            _ => 0.0,
        },
    }
}

/// Server: height of a dead body.
pub fn body_z(ground_z: f32, ticks_since_death: u32) -> f32 {
    ground_z + eval(ticks_since_death).body_offset
}

/// Client: the place of death below a body whose height was sampled at that very tick.
pub fn ground_z(body_z: f32, ticks_since_death: u32) -> f32 {
    body_z - eval(ticks_since_death).body_offset
}

/// Height of the saucer's lower edge.
pub fn ufo_z(ground_z: f32, state: &State) -> f32 {
    ground_z + UFO_HOVER + state.ufo_offset
}

/// Frame of the running lights.
pub fn ufo_frame(ticks_since_death: u32, frames: u32) -> u32 {
    (ticks_since_death / UFO_TICKS_PER_FRAME)
        .checked_rem(frames)
        .unwrap_or(0)
}

/// Colour the body fades to: the pale yellow of the beam.
const DISSOLVE_TARGET: u8 = 16 + 36 * 5 + 6 * 5 + 3;

/// Fades a colour of the 6x6x6 cube towards the beam. Other colours change only at the very end.
pub fn dissolve_color(color: u8, amount: f32) -> u8 {
    let a = amount.clamp(0.0, 1.0);
    if a <= 0.0 {
        return color;
    }
    if !(16..=231).contains(&color) {
        return if a >= 1.0 { DISSOLVE_TARGET } else { color };
    }
    let v = color - 16;
    let mix = |from: u8, to: f32| {
        let from = f32::from(from);
        ((from + (to - from) * a + 0.5) as u8).min(5)
    };
    16 + 36 * mix(v / 36, 5.0) + 6 * mix(v / 6 % 6, 5.0) + mix(v % 6, 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The camera follows at half the distance per frame and jumps beyond 5 units.
    #[test]
    fn the_lift_is_smooth_enough_for_the_camera() {
        for t in 0..RESPAWN_TICKS {
            let step = eval(t + 1).body_offset - eval(t).body_offset;
            assert!((0.0..=2.4).contains(&step), "tick {t}: {step}");
            assert_eq!(ground_z(body_z(-37.5, t), t), -37.5, "tick {t}");
        }
    }

    #[test]
    fn the_saucer_leaves_only_after_taking_the_body() {
        let mut last = Phase::Fall;
        for t in 0..RESPAWN_TICKS {
            let s = eval(t);
            assert!(s.phase >= last);
            last = s.phase;
            if s.beam_length > 0.0 {
                assert_eq!(s.ufo_offset, 0.0, "beam from a moving saucer at {t}");
            }
            if s.dissolve > 0.0 && s.body_visible {
                assert_eq!(s.phase, Phase::Lift);
            }
        }
        assert_eq!(last, Phase::Done);
    }
}
