//! Plays the sounds: 16 tracks used in turn and the forest, which never stops.

use bevy::prelude::*;
use bevy_kira_audio::prelude::*;

use super::{Foot, Sound, SoundCue, Surface};

const TRACKS: usize = 16;

/// Seconds at which the slices of `footsteps.ogg` begin and end: left and right foot
/// for every surface.
const FOOTSTEPS: [[f64; 2]; 14] = [
    [0.000419, 0.520963],
    [0.520963, 0.766927],
    [0.766927, 1.374999],
    [1.374580, 1.868730],
    [1.868730, 2.220544],
    [2.220544, 2.598617],
    [2.598617, 2.950431],
    [2.950431, 3.328503],
    [3.328503, 3.706576],
    [3.706576, 4.058390],
    [4.058390, 4.499569],
    [4.499569, 4.888503],
    [4.888503, 5.470454],
    [5.470454, 6.163583],
];

/// Turns the sound off. Everything goes on in silence.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mute(pub bool);

impl Mute {
    fn master_volume(self) -> f32 {
        if self.0 { 0.0 } else { 1.0 }
    }
}

#[derive(Resource)]
pub(super) struct Samples {
    footsteps: Handle<AudioSource>,
    /// Left and right foot for every surface, empty until the file is loaded.
    slices: Vec<Handle<AudioSource>>,
    jump: Handle<AudioSource>,
    attack: Handle<AudioSource>,
    hurt: Handle<AudioSource>,
    die: Handle<AudioSource>,
}

/// A sound that has been started and its share of the master volume.
struct Playing {
    instance: Handle<AudioInstance>,
    volume: f32,
}

#[derive(Resource, Default)]
pub(super) struct Tracks {
    playing: [Option<Playing>; TRACKS],
    next: usize,
    forest: Option<Playing>,
    /// Whether the last step of unknown side was a right one.
    was_right: bool,
}

impl Tracks {
    /// Column of the slices for a foot: 0 left, 1 right.
    fn side(&mut self, foot: Foot) -> usize {
        match foot {
            Foot::Left => 0,
            Foot::Right => 1,
            Foot::Next => {
                self.was_right = !self.was_right;
                self.was_right as usize
            }
        }
    }

    /// The track for the next sound, which replaces what still plays on it.
    fn take_track(&mut self) -> usize {
        let track = self.next;
        self.next = (track + 1) % TRACKS;
        track
    }
}

fn slice_index(surface: Surface, side: usize) -> usize {
    2 * surface as usize + side
}

/// Volumes are linear, the audio library counts in decibels.
fn decibels(volume: f32) -> f32 {
    if volume > 0.0 {
        (20.0 * volume.log10()).max(-60.0)
    } else {
        // Silence for the library.
        -60.0
    }
}

pub(super) fn load_samples(
    mut commands: Commands,
    assets: Option<Res<AssetServer>>,
    audio: Res<Audio>,
    mute: Res<Mute>,
    mut tracks: ResMut<Tracks>,
) {
    let Some(assets) = assets else {
        return;
    };
    let load = |name: &str| assets.load(format!("samples/{name}.ogg"));
    commands.insert_resource(Samples {
        footsteps: load("footsteps"),
        slices: Vec::new(),
        jump: load("jump"),
        attack: load("attack"),
        hurt: load("hurt"),
        die: load("die"),
    });
    let instance = audio
        .play(load("forest"))
        .looped()
        .with_volume(decibels(mute.master_volume()))
        .handle();
    tracks.forest = Some(Playing {
        instance,
        volume: 1.0,
    });
}

pub(super) fn cut_footsteps(
    samples: Option<ResMut<Samples>>,
    mut sources: ResMut<Assets<AudioSource>>,
) {
    let Some(mut samples) = samples else {
        return;
    };
    if !samples.slices.is_empty() {
        return;
    }
    let Some(footsteps) = sources.get(&samples.footsteps).cloned() else {
        return;
    };
    samples.slices = FOOTSTEPS
        .iter()
        .map(|&[start, end]| {
            sources.add(AudioSource {
                sound: footsteps.sound.slice(start..end),
            })
        })
        .collect();
}

pub(super) fn play_cues(
    mut cues: MessageReader<SoundCue>,
    samples: Option<Res<Samples>>,
    audio: Res<Audio>,
    mute: Res<Mute>,
    mut tracks: ResMut<Tracks>,
    mut instances: ResMut<Assets<AudioInstance>>,
) {
    let Some(samples) = samples else {
        return;
    };
    for cue in cues.read() {
        let source = match cue.sound {
            Sound::Step { foot, surface } => {
                let index = slice_index(surface, tracks.side(foot));
                match samples.slices.get(index) {
                    Some(slice) => slice,
                    None => continue,
                }
            }
            Sound::Jump => &samples.jump,
            Sound::Attack => &samples.attack,
            Sound::Hurt => &samples.hurt,
            Sound::Die => &samples.die,
        };
        let volume = cue.volume as f32 / u16::MAX as f32;
        let instance = audio
            .play(source.clone())
            .with_volume(decibels(volume * mute.master_volume()))
            .handle();
        let track = tracks.take_track();
        let old = tracks.playing[track].replace(Playing { instance, volume });
        if let Some(old) = old.and_then(|old| instances.get_mut(&old.instance)) {
            old.stop(AudioTween::default());
        }
    }
}

/// Applies the master volume to everything that already plays.
pub(super) fn change_volume(
    mute: Res<Mute>,
    tracks: Res<Tracks>,
    mut instances: ResMut<Assets<AudioInstance>>,
) {
    for playing in tracks.playing.iter().chain([&tracks.forest]).flatten() {
        if let Some(instance) = instances.get_mut(&playing.instance) {
            let volume = playing.volume * mute.master_volume();
            instance.set_decibels(decibels(volume), AudioTween::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_tracks_take_turns() {
        let mut tracks = Tracks::default();
        let taken: Vec<_> = (0..18).map(|_| tracks.take_track()).collect();
        assert_eq!(taken[..16], (0..16).collect::<Vec<_>>());
        assert_eq!(taken[16..], [0, 1]);
    }

    #[test]
    fn unknown_feet_alternate_beginning_with_the_right_one() {
        let mut tracks = Tracks::default();
        let sides = [Foot::Next, Foot::Left, Foot::Next, Foot::Next].map(|foot| tracks.side(foot));
        assert_eq!(sides, [1, 0, 0, 1]);
    }

    #[test]
    fn volume_is_linear() {
        assert_eq!(decibels(1.0), 0.0);
        assert!((decibels(0.5) + 6.0206).abs() < 1e-3);
        assert_eq!(decibels(0.0), -60.0);
    }

    #[test]
    fn slices_follow_the_surfaces() {
        assert_eq!(FOOTSTEPS[slice_index(Surface::Rock, 0)][0], 0.000419);
        assert_eq!(FOOTSTEPS[slice_index(Surface::Water, 1)][1], 6.163583);
        assert!(FOOTSTEPS.iter().all(|[start, end]| start < end));
    }
}
