//! Snapshots arrive unevenly and 30 times a second. These make smooth motion of them, for display
//! only.

use std::collections::VecDeque;

use crate::protocol::{TICK_US, life, wrap_degrees};

/// Others are shown this much late, so that there is nearly always a next position to move to.
const DELAY_US: u64 = 120_000;
const MAX_SAMPLES: usize = 8;
/// A longer way between two snapshots is a jump.
const JUMP_DISTANCE: f32 = 50.0;

/// Where somebody stands and looks to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub pos: [f32; 3],
    /// Degrees.
    pub dir: f32,
}

/// Another player: moves from sample to sample, a little late.
#[derive(Debug, Clone, Default)]
pub struct RemoteTrack {
    samples: VecDeque<Sample>,
    latest: Pose,
    life: u8,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    pose: Pose,
    tick: u32,
    time_us: u64,
}

impl RemoteTrack {
    /// Before the first snapshot.
    pub fn place(&mut self, pose: Pose, life: u8) {
        self.latest = pose;
        self.life = life;
    }

    pub fn push(&mut self, pose: Pose, life: u8, tick: u32, arrival_us: u64) {
        let revived = self.life == life::DEAD && life == life::ALIVE;
        let jumped = self.samples.back().is_some_and(|sample| {
            distance_squared(sample.pose.pos, pose.pos) >= JUMP_DISTANCE * JUMP_DISTANCE
        });
        if revived || jumped {
            self.samples.clear();
        }
        self.latest = pose;
        self.life = life;
        let time_us = self.samples.back().map_or(arrival_us, |previous| {
            // The ticks of the server are even, arrivals are not.
            let time = match tick.saturating_sub(previous.tick) {
                ticks @ 1..=8 => previous.time_us + u64::from(ticks) * TICK_US,
                _ => arrival_us,
            };
            time.max(previous.time_us + 1)
        });
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample {
            pose: Pose {
                pos: pose.pos,
                dir: wrap_degrees(pose.dir),
            },
            tick,
            time_us,
        });
    }

    /// For somebody whose life ended without a snapshot.
    pub fn set_life(&mut self, life: u8) {
        self.life = life;
    }

    pub fn sample(&self, now_us: u64) -> Pose {
        let time = now_us.saturating_sub(DELAY_US);
        let pairs = || self.samples.iter().zip(self.samples.iter().skip(1)).rev();
        let Some((older, newer)) = pairs()
            .find(|(older, newer)| (older.time_us..=newer.time_us).contains(&time))
            .or_else(|| pairs().next())
        else {
            return self.latest;
        };
        if time > newer.time_us {
            return newer.pose;
        }
        let passed = time.saturating_sub(older.time_us) as f64;
        let part = (passed / (newer.time_us - older.time_us) as f64) as f32;
        let turn = wrap_degrees(newer.pose.dir - older.pose.dir);
        Pose {
            pos: std::array::from_fn(|axis| {
                older.pose.pos[axis] + (newer.pose.pos[axis] - older.pose.pos[axis]) * part
            }),
            dir: wrap_degrees(older.pose.dir + turn * part),
        }
    }
}

/// The own character: follows the latest snapshot, without delay.
#[derive(Debug, Clone, Default)]
pub struct LocalTrack {
    shown: Option<Shown>,
}

#[derive(Debug, Clone, Copy)]
struct Shown {
    pose: Pose,
    life: u8,
    time_us: u64,
}

impl LocalTrack {
    const CATCH_UP_MS: f32 = 140.0;
    const SMALLEST_PART: f32 = 0.08;
    /// In one frame.
    const LONGEST_STEP: f32 = 2.0;
    const TELEPORT_DISTANCE: f32 = 16.0;
    /// After a longer pause, a long way is no teleport.
    const TELEPORT_MS: f32 = 250.0;

    pub fn follow(&mut self, target: Pose, life: u8, now_us: u64) -> Pose {
        let pose = self
            .shown
            .filter(|shown| shown.life == life)
            .and_then(|shown| Self::step(shown, target, now_us))
            .unwrap_or(Pose {
                pos: target.pos,
                dir: wrap_degrees(target.dir),
            });
        self.shown = Some(Shown {
            pose,
            life,
            time_us: now_us,
        });
        pose
    }

    fn step(shown: Shown, target: Pose, now_us: u64) -> Option<Pose> {
        let passed_ms = now_us.saturating_sub(shown.time_us) as f32 / 1000.0;
        let from = shown.pose;
        if distance_squared(from.pos, target.pos) > Self::TELEPORT_DISTANCE.powi(2)
            && passed_ms <= Self::TELEPORT_MS
        {
            return None;
        }
        let part =
            (passed_ms.min(Self::CATCH_UP_MS) / Self::CATCH_UP_MS).clamp(Self::SMALLEST_PART, 1.0);
        let mut step: [f32; 3] =
            std::array::from_fn(|axis| (target.pos[axis] - from.pos[axis]) * part);
        let length_squared = distance_squared(step, [0.0; 3]);
        if length_squared > Self::LONGEST_STEP * Self::LONGEST_STEP {
            let scale = Self::LONGEST_STEP / length_squared.sqrt();
            step = step.map(|axis| axis * scale);
        }
        let turn = wrap_degrees(target.dir - from.dir);
        Some(Pose {
            pos: std::array::from_fn(|axis| from.pos[axis] + step[axis]),
            dir: wrap_degrees(from.dir + turn * part),
        })
    }
}

pub(super) fn distance_squared(from: [f32; 3], to: [f32; 3]) -> f32 {
    let [x, y, z] = std::array::from_fn(|axis| to[axis] - from[axis]);
    x * x + y * y + z * z
}

#[cfg(test)]
mod tests {
    use super::*;

    /// See `scripts/cp437_reference/record_net.cpp`.
    #[test]
    fn motion_is_the_same_as_in_cpp() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/golden/net/root/smoothing.txt"
        );
        let recording = std::fs::read_to_string(path).unwrap();
        let mut remote = RemoteTrack::default();
        let mut local = LocalTrack::default();
        let mut latest = (Pose::default(), life::ALIVE);
        let mut compared = 0;
        for line in recording.lines() {
            let words: Vec<&str> = line.split(' ').collect();
            let time: u64 = words[1].parse().unwrap();
            let numbers: Vec<f32> = words[words.len() - 4..]
                .iter()
                .map(|word| f32::from_bits(u32::from_str_radix(word, 16).unwrap()))
                .collect();
            let pose = Pose {
                pos: [numbers[0], numbers[1], numbers[2]],
                dir: numbers[3],
            };
            let shown = match words[0] {
                "snapshot" => {
                    latest = (pose, words[3].parse().unwrap());
                    remote.push(pose, latest.1, words[2].parse().unwrap(), time);
                    continue;
                }
                "remote" => remote.sample(time),
                _ => local.follow(latest.0, latest.1, time),
            };
            let bits = |pose: Pose| (pose.pos.map(f32::to_bits), pose.dir.to_bits());
            assert_eq!(bits(shown), bits(pose), "{line}");
            compared += 1;
        }
        assert!(compared > 1000, "{compared}");
    }
}
