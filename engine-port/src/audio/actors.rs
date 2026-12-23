//! Sounds of everybody the server reports, found by comparing snapshots. Port of
//! `ObserveSnapshotAudioTransition` in `network_ingest_snapshot.cpp`.

use std::collections::HashMap;

use asciicker_sim::movement::{self, Mount};
use asciicker_sim::server::WATER;
use bevy::prelude::*;

use super::{FULL_VOLUME, Sound, SoundCue, Surface};
use crate::session::Game;

/// Ticks between two footsteps.
const STEP_TICKS: u32 = 8;
/// Square of the way an actor has to make between two snapshots to be heard.
const STEP_DISTANCE_SQUARED: f32 = 0.36;

/// How a snapshot shows an actor. One message per actor and snapshot.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum ActorSound {
    Seen {
        id: u16,
        /// The player who listens.
        own: bool,
        alive: bool,
        hp: i16,
        attacking: bool,
        moving: bool,
        /// On the way up after a jump.
        jumping: bool,
        /// The height is raw.
        pos: [f32; 3],
        /// Server tick of this state.
        tick: u32,
    },
    /// Out of sight; nothing is heard when it comes back.
    Gone { id: u16 },
}

/// The last snapshot of an actor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Memory {
    lives: bool,
    hp: i16,
    attacking: bool,
    jumping: bool,
    pos: [f32; 3],
    /// When it was heard walking, in units of `STEP_TICKS`.
    step: u32,
}

/// Volume at a distance.
fn spatial_volume(distance: f32) -> u16 {
    (FULL_VOLUME as f32 / (1.0 + distance / 10.0)) as u16
}

/// Notes what a snapshot shows of an actor and returns what can be heard of it since
/// the last one.
fn observe(
    memories: &mut HashMap<u16, Memory>,
    message: ActorSound,
    listener: Option<[f32; 3]>,
    surface: impl Fn([f32; 3]) -> Surface,
) -> Vec<SoundCue> {
    let (id, own, alive, hp, attacking, moving, jumping, pos, tick) = match message {
        ActorSound::Gone { id } => {
            memories.remove(&id);
            return Vec::new();
        }
        ActorSound::Seen {
            id,
            own,
            alive,
            hp,
            attacking,
            moving,
            jumping,
            pos,
            tick,
        } => (id, own, alive, hp, attacking, moving, jumping, pos, tick),
    };
    let mut now = Memory {
        lives: alive && hp > 0,
        hp,
        attacking,
        jumping,
        pos,
        step: 0,
    };
    let Some(before) = memories.get(&id).copied() else {
        memories.insert(id, now);
        return Vec::new();
    };
    now.step = before.step;

    let volume = match listener {
        Some(listener) if !own => spatial_volume(Vec3::from(listener).distance(Vec3::from(pos))),
        _ => FULL_VOLUME,
    };
    let mut sounds = Vec::new();
    if volume > 0 {
        if before.lives && !now.lives {
            sounds.push(Sound::Die);
        } else if now.lives && hp < before.hp {
            sounds.push(Sound::Hurt);
        }
        if now.lives && attacking && !before.attacking {
            sounds.push(Sound::Attack);
        }
        // Not heard in C++ since its server moves everybody.
        if now.lives && jumping && !before.jumping {
            sounds.push(Sound::Jump);
        }
        let [x, y] = [0, 1].map(|i| pos[i] - before.pos[i]);
        let step = tick / STEP_TICKS;
        if now.lives
            && moving
            && x * x + y * y > STEP_DISTANCE_SQUARED
            && step != before.step
        {
            now.step = step;
            sounds.push(Sound::Step(surface(pos)));
        }
    }
    memories.insert(id, now);
    sounds
        .into_iter()
        .map(|sound| SoundCue { sound, volume })
        .collect()
}

pub(super) fn hear_actors(
    mut messages: MessageReader<ActorSound>,
    mut memories: Local<HashMap<u16, Memory>>,
    mut listener: Local<Option<[f32; 3]>>,
    game: Res<Game>,
    mut cues: MessageWriter<SoundCue>,
) {
    let messages: Vec<_> = messages.read().copied().collect();
    for message in &messages {
        if let ActorSound::Seen { own: true, pos, .. } = message {
            *listener = Some(*pos);
        }
    }
    let surface_at = |pos| {
        game.surroundings()
            .and_then(|map| {
                movement::material_below(map, pos, movement::height(Mount::None), WATER)
            })
            .map_or(Surface::default(), |material| {
                Surface::ALL[material as usize]
            })
    };
    for message in messages {
        cues.write_batch(observe(&mut memories, message, *listener, surface_at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot of actor 1 as C++ was given it.
    fn seen(alive: bool, hp: i16, attacking: bool, x: Option<f32>, tick: u32) -> ActorSound {
        ActorSound::Seen {
            id: 1,
            own: false,
            alive,
            hp,
            attacking,
            moving: x.is_some(),
            jumping: false,
            pos: [x.unwrap_or(0.0), 0.0, 0.0],
            tick,
        }
    }

    fn heard(snapshots: &[ActorSound]) -> Vec<Sound> {
        let mut memories = HashMap::new();
        snapshots
            .iter()
            .flat_map(|&snapshot| {
                observe(&mut memories, snapshot, Some([0.0; 3]), |_| Surface::Wood)
            })
            .map(|cue| cue.sound)
            .collect()
    }

    #[test]
    fn fights_are_heard() {
        let whole = seen(true, 100, false, None, 80);
        let hurt = seen(true, 60, false, None, 80);
        let dead = seen(false, 0, false, None, 80);
        let attacking = seen(true, 100, true, None, 80);
        assert_eq!(heard(&[whole, whole]), []);
        assert_eq!(heard(&[whole, hurt, whole]), [Sound::Hurt]);
        assert_eq!(heard(&[hurt, dead, dead]), [Sound::Die]);
        assert_eq!(heard(&[whole, attacking, attacking]), [Sound::Attack]);
        assert_eq!(heard(&[whole, ActorSound::Gone { id: 1 }, dead]), []);
    }

    #[test]
    fn steps_have_the_surface_below_and_one_per_eight_ticks() {
        let walk: Vec<_> = (80..112)
            .map(|tick| seen(true, 100, false, Some(tick as f32), tick))
            .collect();
        assert_eq!(heard(&walk), [Sound::Step(Surface::Wood); 4]);
    }

    #[test]
    fn a_jump_is_heard_once() {
        let jump = |is_jumping| {
            let mut snapshot = seen(true, 100, false, None, 80);
            if let ActorSound::Seen { jumping, .. } = &mut snapshot {
                *jumping = is_jumping;
            }
            snapshot
        };
        let jumps = [false, true, true, false, true].map(jump);
        assert_eq!(heard(&jumps), [Sound::Jump; 2]);
    }

    #[test]
    fn volume_falls_with_the_distance() {
        let volumes = [0.0, 10.0, 30.0, 1e6].map(spatial_volume);
        assert_eq!(volumes, [65535, 32767, 16383, 0]);
    }

    /// See scripts/cp437_reference/record_input.cpp.
    #[test]
    fn sounds_match_the_cp437_runtime() {
        let recording = include_str!("../../tests/golden/cp437_input/snapshots.txt");
        let mut memories = HashMap::new();
        let mut heard = 0;
        for line in recording.lines().filter(|line| !line.starts_with('#')) {
            let (snapshot, expected) = line.split_once(" :").unwrap();
            let fields: Vec<f64> = snapshot
                .split(' ')
                .map(|field| field.parse().unwrap())
                .collect();
            let id = fields[0] as u16;
            let message = if fields[1] != 0.0 {
                ActorSound::Gone { id }
            } else {
                ActorSound::Seen {
                    id,
                    own: false,
                    alive: fields[2] != 0.0,
                    hp: fields[3] as i16,
                    attacking: fields[4] != 0.0,
                    moving: fields[5] != 0.0,
                    jumping: false,
                    pos: [6, 7, 8].map(|i| fields[i] as f32),
                    tick: fields[9] as u32,
                }
            };
            let cues = observe(&mut memories, message, Some([0.0; 3]), |_| Surface::Rock);
            let cues: Vec<_> = cues
                .iter()
                .map(|cue| {
                    let name = match cue.sound {
                        Sound::Step(_) => "step",
                        Sound::Jump => "jump",
                        Sound::Attack => "attack",
                        Sound::Hurt => "hurt",
                        Sound::Die => "die",
                    };
                    format!("{name}:{}", cue.volume)
                })
                .collect();
            assert_eq!(cues.join(" "), expected.trim(), "{line}");
            heard += cues.len();
        }
        assert!(heard > 200, "{heard}");
    }
}
