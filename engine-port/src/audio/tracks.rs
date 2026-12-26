//! Plays the sounds: 16 tracks used in turn and the forest, which never stops.

use bevy::prelude::*;
use bevy_kira_audio::prelude::*;
use symphonia::core::errors::Error;

use super::{Sound, SoundCue, Surface, ogg};
use crate::files::{self, base_path};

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
    forest: Handle<AudioSource>,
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
    pending: [Option<(Handle<AudioSource>, f32)>; TRACKS],
    next: usize,
    forest: Option<Playing>,
    /// Whether the last step was a right one.
    was_right: bool,
}

impl Tracks {
    /// Column of the slices for the next foot: 0 left, 1 right.
    fn next_side(&mut self) -> usize {
        self.was_right = !self.was_right;
        self.was_right as usize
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

pub(super) fn load_samples(mut commands: Commands, assets: Option<Res<AssetServer>>) {
    let Some(assets) = assets else {
        return;
    };
    let load = |name: &str| {
        let path = base_path().join(format!("assets/samples/{name}.ogg"));
        assets.add_async(async move {
            let sound = ogg::unpack(files::read(&path)?.into())?;
            Ok::<_, Error>(AudioSource { sound })
        })
    };
    commands.insert_resource(Samples {
        forest: load("forest"),
        footsteps: load("footsteps"),
        slices: Vec::new(),
        jump: load("jump"),
        attack: load("attack"),
        hurt: load("hurt"),
        die: load("die"),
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
    sources: Res<Assets<AudioSource>>,
    audio: Res<Audio>,
    mute: Res<Mute>,
    mut tracks: ResMut<Tracks>,
    mut instances: ResMut<Assets<AudioInstance>>,
) {
    let Some(samples) = samples else {
        return;
    };
    // Kira retries missing sources with the original volume. A mute change
    // cannot reach those commands because their instances don't exist yet.
    if tracks.forest.is_none() && sources.contains(&samples.forest) {
        let instance = audio
            .play(samples.forest.clone())
            .looped()
            .with_volume(decibels(mute.master_volume()))
            .handle();
        tracks.forest = Some(Playing {
            instance,
            volume: 1.0,
        });
    }
    for cue in cues.read() {
        let source = match cue.sound {
            Sound::Step(surface) => {
                let index = slice_index(surface, tracks.next_side());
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
        let track = tracks.take_track();
        tracks.pending[track] = Some((source.clone(), volume));
        let old = tracks.playing[track].take();
        if let Some(old) = old.and_then(|old| instances.get_mut(&old.instance)) {
            old.stop(AudioTween::default());
        }
    }
    for track in 0..TRACKS {
        if let Some((source, volume)) =
            tracks.pending[track].take_if(|(source, _)| sources.contains(source.id()))
        {
            let instance = audio
                .play(source)
                .with_volume(decibels(volume * mute.master_volume()))
                .handle();
            tracks.playing[track] = Some(Playing { instance, volume });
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
    fn loading_sounds_wait_for_the_current_mute_setting() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<AudioSource>()
            .init_asset::<AudioInstance>()
            .init_resource::<Audio>()
            .init_resource::<Mute>()
            .init_resource::<Tracks>()
            .add_message::<SoundCue>()
            .add_systems(Startup, load_samples)
            .add_systems(PostUpdate, play_cues);
        app.update();
        // No audio backend or asset loader. Simulate a slow download while
        // the saved settings take effect and an actor emits a sound.
        app.world_mut().resource_mut::<Mute>().0 = true;
        app.world_mut().write_message(SoundCue {
            sound: Sound::Jump,
            volume: super::super::FULL_VOLUME / 2,
        });
        app.update();
        let tracks = app.world().resource::<Tracks>();
        assert!(tracks.forest.is_none(), "forest queued before decoding");
        assert!(tracks.playing[0].is_none(), "jump queued before decoding");
        assert!(tracks.pending[0].is_some());

        let samples = app.world().resource::<Samples>();
        let ids = [samples.forest.id(), samples.jump.id()];
        let mut sources = app.world_mut().resource_mut::<Assets<AudioSource>>();
        for id in ids {
            let sound = StaticSoundData {
                sample_rate: 44100,
                frames: vec![Frame::ZERO; 8].into(),
                settings: StaticSoundSettings::default(),
                slice: None,
            };
            sources.insert(id, AudioSource { sound }).unwrap();
        }
        app.update();
        let tracks = app.world().resource::<Tracks>();
        let forest = tracks.forest.as_ref().unwrap().instance.clone();
        let jump = tracks.playing[0].as_ref().unwrap();
        let instance = jump.instance.clone();
        assert!(tracks.pending[0].is_none());
        assert_eq!(
            decibels(jump.volume * app.world().resource::<Mute>().master_volume()),
            -60.0
        );

        // Unmuting should keep the same sounds and restore their relative levels.
        app.world_mut().resource_mut::<Mute>().0 = false;
        app.update();
        let tracks = app.world().resource::<Tracks>();
        assert_eq!(tracks.forest.as_ref().unwrap().instance, forest);
        let jump = tracks.playing[0].as_ref().unwrap();
        assert_eq!(jump.instance, instance);
        assert!((jump.volume - 0.5).abs() < 0.001);
    }

    #[test]
    fn sixteen_tracks_take_turns() {
        let mut tracks = Tracks::default();
        let taken: Vec<_> = (0..18).map(|_| tracks.take_track()).collect();
        assert_eq!(taken[..16], (0..16).collect::<Vec<_>>());
        assert_eq!(taken[16..], [0, 1]);
    }

    #[test]
    fn feet_alternate_beginning_with_the_right_one() {
        let mut tracks = Tracks::default();
        assert_eq!([(); 3].map(|_| tracks.next_side()), [1, 0, 1]);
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
