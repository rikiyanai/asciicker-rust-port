//! Sound: footsteps by surface, jumps, fights and the forest in the background.
//!
//! Whoever receives snapshots writes `ActorSound`, which ends up as `SoundCue`s on 16
//! tracks of `bevy_kira_audio`.

mod actors;
mod ogg;
mod tracks;

use bevy::prelude::*;

pub use actors::ActorSound;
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
    Step(Surface),
    Jump,
    Attack,
    Hurt,
    Die,
}

/// What somebody steps on, in the order of the slices of `footsteps.ogg`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Surface {
    Rock,
    Wood,
    Dirt,
    #[default]
    Grass,
    Bush,
    Blood,
    Water,
}

impl Surface {
    const ALL: [Surface; 7] = [
        Surface::Rock,
        Surface::Wood,
        Surface::Dirt,
        Surface::Grass,
        Surface::Bush,
        Surface::Blood,
        Surface::Water,
    ];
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
            .add_systems(Update, (actors::hear_actors, tracks::cut_footsteps))
            // Settings apply in Update, and Kira consumes play commands in PostUpdate.
            .add_systems(
                PostUpdate,
                (
                    tracks::play_cues,
                    tracks::change_volume.run_if(resource_changed::<Mute>),
                )
                    .chain()
                    .before(bevy_kira_audio::AudioSystemSet::PlayTypedChannels),
            );
    }
}
