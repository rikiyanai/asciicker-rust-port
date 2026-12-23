//! Sound: footsteps by surface, jumps, fights and the forest in the background.
//!
//! Whoever moves the player's character writes the `step_sounds` of every step, whoever
//! receives snapshots writes `ActorSound`; both end up as `SoundCue`s on 16 tracks of
//! `bevy_kira_audio`.

mod actors;
mod steps;
mod surface;
mod tracks;

use bevy::prelude::*;

pub use actors::ActorSound;
pub use steps::{StepOutcome, step_sounds};
pub use surface::{Surface, surface_below};
pub use tracks::Mute;

/// The loudest a sound can be.
pub const FULL_VOLUME: u16 = u16::MAX;

/// A sound to be played at once.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundCue {
    pub sound: Sound,
    /// Linear.
    pub volume: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Step { foot: Foot, surface: Surface },
    Jump,
    Attack,
    Hurt,
    Die,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    Left,
    Right,
    /// The other one than the last time somebody did not know.
    Next,
}

/// Named so because `bevy_kira_audio` has an `AudioPlugin`, which this one adds.
pub struct AsciickerAudioPlugin;

impl Plugin for AsciickerAudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bevy_kira_audio::AudioPlugin)
            .add_message::<SoundCue>()
            .add_message::<ActorSound>()
            .init_resource::<Mute>()
            .init_resource::<tracks::Tracks>()
            .add_systems(Startup, tracks::load_samples)
            .add_systems(
                Update,
                (
                    actors::hear_actors,
                    tracks::cut_footsteps,
                    tracks::play_cues,
                    tracks::change_volume.run_if(resource_changed::<Mute>),
                )
                    .chain(),
            );
    }
}
