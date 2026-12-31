//! Snapshots arrive unevenly and 30 times a second. These make smooth motion of them, for display
//! only.

use std::collections::VecDeque;

use crate::protocol::{TICK_US, life, wrap_degrees};

/// Others are shown this much late, so that there is nearly always a next position to move to.
const DELAY_US: u64 = 120_000;
/// So many messages, half a second, must all have come early before their time is moved back.
const WATCHED_MESSAGES: u32 = 15;
/// In one tick, so that nobody visibly hurries.
const MAX_BACK_US: u64 = TICK_US / 4;
/// More are kept only as long as they are still to be shown.
const KEPT_SAMPLES: usize = 8;
/// A longer way between two snapshots is a jump.
const JUMP_DISTANCE: f32 = 50.0;
/// The same for the own character.
const TELEPORT_DISTANCE: f32 = 16.0;

/// Where somebody stands and looks to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub pos: [f32; 3],
    /// Degrees.
    pub dir: f32,
}

/// Another player or a creature: moves from sample to sample, a little late.
#[derive(Debug, Clone)]
pub struct RemoteTrack {
    delay_us: u64,
    jump_distance: f32,
    samples: VecDeque<Sample>,
    latest: Pose,
    life: u8,
    shift: Shift,
}

/// How much later than by their ticks the samples are, because messages came late.
#[derive(Debug, Clone, Copy, Default)]
struct Shift {
    total_us: u64,
    /// The part of it that is being given back.
    spare_us: u64,
    /// Of the messages watched since: how early the least early one was.
    least_early_us: u64,
    watched: u32,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    pose: Pose,
    tick: u32,
    time_us: u64,
}

impl Default for RemoteTrack {
    fn default() -> Self {
        Self::new(DELAY_US, JUMP_DISTANCE)
    }
}

impl RemoteTrack {
    fn new(delay_us: u64, jump_distance: f32) -> Self {
        Self {
            delay_us,
            jump_distance,
            samples: VecDeque::new(),
            latest: Pose::default(),
            life: life::ALIVE,
            shift: Shift::default(),
        }
    }

    fn max_clock_error_us(&self) -> u64 {
        self.delay_us / 2
    }

    /// Before the first snapshot.
    pub fn place(&mut self, pose: Pose, life: u8) {
        self.latest = pose;
        self.life = life;
    }

    pub fn push(&mut self, pose: Pose, life: u8, tick: u32, arrival_us: u64) {
        let revived = self.life == life::DEAD && life == life::ALIVE;
        let jumped = self.samples.back().is_some_and(|sample| {
            way_squared(sample.pose.pos, pose.pos) >= self.jump_distance * self.jump_distance
        });
        if revived || jumped {
            self.samples.clear();
        }
        self.latest = pose;
        self.life = life;
        let previous = self.samples.back().copied();
        let ticks = previous.map_or(0, |previous| tick.saturating_sub(previous.tick));
        let time_us = match previous {
            Some(previous) if (1..=8).contains(&ticks) => {
                let even_us = previous.time_us + u64::from(ticks) * TICK_US;
                self.time_of_tick(even_us, arrival_us)
            }
            _ => {
                self.shift = Shift::default();
                arrival_us
            }
        };
        let time_us = previous.map_or(time_us, |previous| time_us.max(previous.time_us + 1));
        // Many can arrive at once, so it is not their number that tells which ones are over.
        let shown_us = arrival_us.saturating_sub(self.delay_us);
        while self.samples.len() >= KEPT_SAMPLES && self.samples[1].time_us <= shown_us {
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

    /// The ticks of the server are even, arrivals are not. But a busy server is slower, and two
    /// clocks never agree for long.
    fn time_of_tick(&mut self, even_us: u64, arrival_us: u64) -> u64 {
        let max_clock_error_us = self.max_clock_error_us();
        let shift = &mut self.shift;
        let earliest = arrival_us.saturating_sub(max_clock_error_us);
        if even_us < earliest {
            *shift = Shift {
                total_us: shift.total_us + earliest - even_us,
                ..Shift::default()
            };
            return earliest;
        }
        // After a long frame many messages arrive at once. The first of them are late, but the
        // server is not slower: all that follow are early then. What they can all spare is not
        // needed for an uneven network either.
        let back = shift.spare_us.min(MAX_BACK_US);
        shift.spare_us -= back;
        shift.total_us -= back;
        let latest = arrival_us + max_clock_error_us;
        if even_us - back > latest {
            // The network has become faster since the first message.
            shift.total_us = shift.total_us.max(max_clock_error_us);
        }
        let time = (even_us - back).min(latest);
        let early = time.saturating_sub(arrival_us);
        shift.least_early_us = match shift.watched {
            0 => early,
            _ => early.min(shift.least_early_us),
        };
        shift.watched += 1;
        if shift.watched == WATCHED_MESSAGES {
            shift.spare_us = shift.least_early_us.min(shift.total_us);
            shift.watched = 0;
        }
        time
    }

    /// For somebody whose life ended without a snapshot.
    pub fn set_life(&mut self, life: u8) {
        self.life = life;
    }

    pub fn sample(&self, now_us: u64) -> Pose {
        let time = now_us.saturating_sub(self.delay_us);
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

/// Tells which refresh of the display a picture is for.
///
/// A page starts some pictures late and the next one on time again, and Safari rounds its clock to
/// milliseconds. The display shows them evenly all the same, so motion by the clock of the page
/// would jerk.
#[derive(Debug, Clone, Default)]
struct FrameClock {
    last_us: Option<u64>,
    /// The latest times between two pictures.
    gaps_us: VecDeque<u64>,
}

impl FrameClock {
    const WATCHED_GAPS: usize = 8;
    /// After a longer stall nothing is known about the display.
    const LONGEST_GAP_US: u64 = 100_000;

    /// `shown_us` is what this returned for the picture before, if motion goes on from there.
    fn time_of_picture(&mut self, now_us: u64, shown_us: Option<u64>) -> u64 {
        if let Some(last_us) = self.last_us.replace(now_us) {
            if self.gaps_us.len() == Self::WATCHED_GAPS {
                self.gaps_us.pop_front();
            }
            self.gaps_us.push_back(now_us.saturating_sub(last_us));
        }
        let (Some(shown_us), Some(period)) = (shown_us, self.refresh_period_us()) else {
            return now_us;
        };
        let passed = now_us.saturating_sub(shown_us);
        if passed > Self::LONGEST_GAP_US {
            return now_us;
        }
        // A picture can start late but not early, so only a gap of nearly two periods is two.
        let refreshes = ((passed + period / 4) / period).max(1);
        let expected = shown_us + refreshes * period;
        // The rest is given back slowly. So the time also follows a display that is a bit slower.
        let time = expected + now_us / 8 - expected / 8;
        time.clamp(now_us.saturating_sub(period), now_us + period / 2)
            .max(shown_us)
    }

    /// By the middle one of the gaps, which a few late pictures do not change. None if it fits no
    /// usual display.
    fn refresh_period_us(&self) -> Option<u64> {
        if self.gaps_us.len() < Self::WATCHED_GAPS {
            return None;
        }
        let mut gaps = [0; Self::WATCHED_GAPS];
        for (sorted, gap) in gaps.iter_mut().zip(&self.gaps_us) {
            *sorted = *gap;
        }
        gaps.sort_unstable();
        match gaps[Self::WATCHED_GAPS / 2] {
            6_000..=7_499 => Some(6_944),
            7_500..=9_499 => Some(8_333),
            10_000..=12_499 => Some(11_111),
            // 30 pictures a second are every second refresh.
            14_500..=19_000 | 30_000..=36_500 => Some(16_667),
            _ => None,
        }
    }
}

/// The own character: the way between the snapshots, a little late, and then rounded off.
///
/// To follow the latest snapshot, as [`LocalTrack`] and C++ do, is not even: at 30 pictures a second
/// some of them have two new snapshots and others none, and the whole view moves with this one.
#[derive(Debug, Clone)]
pub struct OwnTrack {
    way: RemoteTrack,
    life: u8,
    shown: Option<ShownOwn>,
    clock: FrameClock,
}

#[derive(Debug, Clone, Copy)]
struct ShownOwn {
    pose: Pose,
    /// Where the way was, before it was rounded off.
    target: Pose,
    time_us: u64,
}

impl Default for OwnTrack {
    fn default() -> Self {
        Self {
            way: RemoteTrack::new(Self::DELAY_US, TELEPORT_DISTANCE),
            life: life::ALIVE,
            shown: None,
            clock: FrameClock::default(),
        }
    }
}

impl OwnTrack {
    /// Two ticks: one until the next snapshot, and one more because a picture can just miss it.
    const DELAY_US: u64 = 2 * TICK_US;
    /// Rounds off what comes even later, and is this much later itself. Both together are as late as
    /// `LocalTrack` was.
    const ROUND_OFF_US: f32 = 32_000.0;

    pub fn push(&mut self, pose: Pose, life: u8, tick: u32, arrival_us: u64) {
        let is_jump = self.way.samples.back().is_some_and(|sample| {
            way_squared(sample.pose.pos, pose.pos) >= TELEPORT_DISTANCE.powi(2)
        });
        if life != self.life || is_jump {
            self.way.samples.clear();
            self.shown = None;
        }
        self.life = life;
        self.way.push(pose, life, tick, arrival_us);
    }

    pub fn sample(&mut self, now_us: u64) -> Pose {
        let last_us = self.shown.map(|shown| shown.time_us);
        let now_us = self.clock.time_of_picture(now_us, last_us);
        let target = self.way.sample(now_us);
        let pose = match self.shown {
            None => target,
            Some(shown) => {
                // The target went evenly from the last one to this one. Then a long picture moves
                // the view as far as two short ones.
                let passed = now_us.saturating_sub(shown.time_us) as f32 / Self::ROUND_OFF_US;
                let kept = (-passed).exp();
                let ramp = if passed > 0.0 {
                    (1.0 - kept) / passed
                } else {
                    1.0
                };
                let follow = |behind: f32, moved: f32| behind * kept + moved * ramp;
                let behind = wrap_degrees(shown.target.dir - shown.pose.dir);
                let turned = wrap_degrees(target.dir - shown.target.dir);
                Pose {
                    pos: std::array::from_fn(|axis| {
                        let before = shown.target.pos[axis];
                        let behind = before - shown.pose.pos[axis];
                        target.pos[axis] - follow(behind, target.pos[axis] - before)
                    }),
                    dir: wrap_degrees(target.dir - follow(behind, turned)),
                }
            }
        };
        self.shown = Some(ShownOwn {
            pose,
            target,
            time_us: now_us,
        });
        pose
    }

    /// The time that the last picture shows. Others have to be shown at the same one, or they
    /// tremble beside the own character.
    pub fn shown_us(&self) -> Option<u64> {
        self.shown.map(|shown| shown.time_us)
    }
}

/// The own character as C++ shows it: follows the latest snapshot, without delay. To compare with
/// what C++ recorded.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub struct LocalTrack {
    shown: Option<Shown>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
struct Shown {
    pose: Pose,
    life: u8,
    time_us: u64,
}

#[cfg(test)]
impl LocalTrack {
    const CATCH_UP_MS: f32 = 140.0;
    const SMALLEST_PART: f32 = 0.08;
    /// In a sixtieth of a second, with this much retained for shorter frames.
    const LONGEST_STEP: f32 = 2.0;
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
        if way_squared(from.pos, target.pos) > TELEPORT_DISTANCE.powi(2)
            && passed_ms <= Self::TELEPORT_MS
        {
            return None;
        }
        let part =
            (passed_ms.min(Self::CATCH_UP_MS) / Self::CATCH_UP_MS).clamp(Self::SMALLEST_PART, 1.0);
        let mut step: [f32; 3] =
            std::array::from_fn(|axis| (target.pos[axis] - from.pos[axis]) * part);
        let length_squared = way_squared(step, [0.0; 3]);
        let longest_step = Self::LONGEST_STEP * (passed_ms * 60.0 / 1000.0).max(1.0);
        if length_squared > longest_step * longest_step {
            let scale = longest_step / length_squared.sqrt();
            step = step.map(|axis| axis * scale);
        }
        let turn = wrap_degrees(target.dir - from.dir);
        Some(Pose {
            pos: std::array::from_fn(|axis| from.pos[axis] + step[axis]),
            dir: wrap_degrees(from.dir + turn * part),
        })
    }
}

/// Heights are in steps, 16 to a unit. C++ takes them for units, and shows jumps in jerks.
fn way_squared(from: [f32; 3], to: [f32; 3]) -> f32 {
    const STEPS: f32 = 16.0;
    distance_squared(
        [from[0], from[1], from[2] / STEPS],
        [to[0], to[1], to[2] / STEPS],
    )
}

pub(super) fn distance_squared(from: [f32; 3], to: [f32; 3]) -> f32 {
    let [x, y, z] = std::array::from_fn(|axis| to[axis] - from[axis]);
    x * x + y * y + z * z
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_track_keeps_turn_life_teleport_and_fast_frame_behavior() {
        let pose = |x, dir| Pose {
            pos: [x, 0.0, 0.0],
            dir,
        };
        let mut track = LocalTrack::default();
        track.follow(pose(0.0, 179.0), life::ALIVE, 1_000_000);
        let turned = track.follow(pose(10.0, -179.0), life::ALIVE, 1_008_333);
        assert!(turned.pos[0] <= 2.0);
        assert!(
            turned.dir > 179.0,
            "turn must use the short way: {}",
            turned.dir
        );
        let teleported = track.follow(pose(100.0, 0.0), life::ALIVE, 1_016_666);
        assert_eq!(teleported.pos[0], 100.0);
        let revived = track.follow(pose(101.0, 30.0), life::DEAD, 1_025_000);
        assert_eq!(revived, pose(101.0, 30.0));
    }

    #[test]
    fn phone_timer_rounding_does_not_make_the_ground_pulse() {
        for hz in [120, 90, 144, 60] {
            check_phone_clock(hz);
        }
        check_phone_clock(30);
    }

    fn check_phone_clock(hz: u64) {
        let mut track = OwnTrack::default();
        let mut previous = 0.0;
        let mut next = 0_u32;
        for frame in 0..6 * hz {
            let now = 1_000_000 + (frame * 1000 / hz) * 1000;
            while u64::from(next) * TICK_US <= now - 1_000_000 {
                let pose = Pose {
                    pos: [next as f32 * 2.8, 0.0, 0.0],
                    dir: 0.0,
                };
                track.push(pose, life::ALIVE, next, now);
                next += 1;
            }
            let x = track.sample(now).pos[0];
            if frame > 90 {
                // 1.5 cells per world unit, 24 device pixels per cell.
                let error = ((x - previous) - 84.0 / hz as f32).abs() * 36.0;
                assert!(
                    error < 0.5,
                    "{hz} Hz frame {frame} deviates by {error} pixels"
                );
            }
            previous = x;
        }
        let after_gap = 7_200_000;
        track.sample(after_gap);
        assert_eq!(track.shown_us(), Some(after_gap));
    }

    /// A phone shows 60 pictures a second, but a busy page starts some of them late, and the one
    /// after it is on time again: gaps of 25 and 8 ms. Now and then one is left out, with a gap of
    /// up to 44 ms. The ground has to move by what the display shows, not by when the page began.
    #[test]
    fn late_and_left_out_frames_do_not_make_the_ground_jerk() {
        let start = 1_000_000;
        for (hz, late_every, late_us, skip_every, rounding) in [
            (60, 7, 8_000, 0, 1000),
            (60, 5, 11_000, 0, 1),
            (60, 0, 0, 40, 1000),
            (60, 9, 6_000, 47, 1000),
            (60, 13, 10_000, 31, 1),
            (120, 11, 4_000, 53, 1000),
        ] {
            let mut track = OwnTrack::default();
            let (mut next, mut previous, mut refresh, mut shown_at) = (0_u32, 0.0, 0_u64, 0);
            let mut worst = 0.0_f32;
            for frame in 1..hz * 12 {
                let is_left_out = skip_every != 0 && frame % skip_every == 0;
                refresh += if is_left_out { 2 } else { 1 };
                let is_late = is_left_out || (late_every != 0 && frame % late_every == 0);
                let late = match (is_late, is_left_out) {
                    (false, _) => 0,
                    (true, true) => 10_000 * 60 / hz,
                    (true, false) => late_us,
                };
                let now = (start + refresh * 1_000_000 / hz + late) / rounding * rounding;
                while start + u64::from(next) * TICK_US <= now {
                    let pose = Pose {
                        pos: [next as f32, 0.0, 0.0],
                        dir: 0.0,
                    };
                    track.push(pose, life::ALIVE, next, now);
                    next += 1;
                }
                let x = track.sample(now).pos[0];
                let even = (refresh - shown_at) as f32 * 30.0 / hz as f32;
                if frame > hz * 2 {
                    // As a part of the step of one picture.
                    worst = worst.max((x - previous - even).abs() * hz as f32 / 30.0);
                }
                (previous, shown_at) = (x, refresh);
            }
            assert!(
                worst < 0.15,
                "{hz} Hz, {late_every}, {late_us}, {skip_every}: {worst}"
            );
        }
    }

    #[test]
    fn camera_follows_starts_stops_and_reversals_without_bouncing() {
        use crate::movement::{self, Mount, MoveInput, MoveState, StepWorld, testing::Flat};

        let flat = Flat(0);
        let mut state = MoveState::standing([0.0; 3]);
        let mut snapshots = vec![state.pos];
        // One start from rest, direct reversal, stop, second start, second stop.
        for tick in 1..=400_u64 {
            let force = match tick {
                31..=100 | 251..=320 => 1.0,
                101..=170 => -1.0,
                _ => 0.0,
            };
            let input = MoveInput {
                force: [0.0, force, 0.0],
                ..Default::default()
            };
            for sub in 0..2 {
                let world = StepWorld {
                    map: &flat,
                    blocks: &[],
                    sphere: None,
                    water: f32::NEG_INFINITY,
                    time_us: (tick * 2 + sub) * 15_000,
                };
                state = movement::step(&state, &input, Mount::None, &world).0;
            }
            snapshots.push(state.pos);
        }
        for fps in [20_u64, 30, 60, 90, 120] {
            let mut track = OwnTrack::default();
            let mut next = 0;
            let mut previous = 0.0;
            let mut signs = Vec::new();
            let mut peak = 0.0_f32;
            for frame in 0..fps * 12 {
                // Periodically deliver a picture late. Feed actual server poses.
                let elapsed = frame * 1_000_000 / fps + if frame % 9 == 0 { 5000 } else { 0 };
                let now = 1_000_000 + elapsed;
                let tick = (elapsed / TICK_US) as usize;
                while next <= tick {
                    let pose = Pose {
                        pos: snapshots[next],
                        dir: 0.0,
                    };
                    track.push(pose, life::ALIVE, next as u32, now);
                    next += 1;
                }
                let y = track.sample(now).pos[1];
                let dy = y - previous;
                peak = peak.max(dy.abs());
                if dy.abs() > 0.001 && signs.last() != Some(&dy.signum()) {
                    signs.push(dy.signum());
                }
                if matches!(tick, 225..=250 | 375..=399) {
                    assert!(dy.abs() < 0.001, "{fps} fps tick {tick}: drift {dy}");
                }
                previous = y;
            }
            eprintln!("{fps} fps: peak {peak:.3}, directions {signs:?}");
            assert_eq!(signs, [1.0, -1.0, 1.0], "{fps} fps");
            assert!(peak * (fps as f32) < 80.0, "{fps} fps: peak {peak}");
        }
    }

    #[test]
    fn own_full_speed_walk_does_not_jump_when_frames_are_slow() {
        use crate::movement::{self, Mount, MoveInput, MoveState, StepWorld, testing::Flat};

        let flat = Flat(0);
        let mut state = MoveState::standing([0.0; 3]);
        let input = MoveInput {
            force: [0.0, 1.0, 0.0],
            ..Default::default()
        };
        let mut snapshots = vec![state.pos];
        for tick in 1..400_u64 {
            for sub in 0..2 {
                let world = StepWorld {
                    map: &flat,
                    blocks: &[],
                    sphere: None,
                    water: f32::NEG_INFINITY,
                    time_us: (tick * 2 + sub) * 15_000,
                };
                state = movement::step(&state, &input, Mount::None, &world).0;
            }
            snapshots.push(state.pos);
        }
        for fps in [20_u64, 24, 30, 60, 120] {
            let (mut cpp, mut own) = (LocalTrack::default(), OwnTrack::default());
            let (mut previous, mut pushed) = ([0.0; 2], 0);
            for frame in 0..fps * 12 {
                let now = 1_000_000 + frame * 1_000_000 / fps;
                let tick = ((now - 1_000_000) / TICK_US) as usize;
                let pose = |tick: usize| Pose {
                    pos: snapshots[tick],
                    dir: 0.0,
                };
                for tick in pushed..=tick {
                    own.push(pose(tick), life::ALIVE, tick as u32, now);
                }
                pushed = tick + 1;
                let shown = [cpp.follow(pose(tick), life::ALIVE, now), own.sample(now)];
                let shown = shown.map(|pose| pose.pos[1]);
                for (shown, previous) in shown.into_iter().zip(previous) {
                    if frame > fps * 2 {
                        let distance = shown - previous;
                        assert!(
                            (0.0..5.0).contains(&distance),
                            "{fps} fps frame {frame}: moved {distance}"
                        );
                        assert!(
                            snapshots[tick][1] - shown < TELEPORT_DISTANCE,
                            "{fps} fps frame {frame}: fell too far behind"
                        );
                    }
                }
                previous = shown;
            }
        }
    }

    /// The C++ client shows others without any smoothing after some seconds of this.
    #[test]
    fn a_slow_server_does_not_end_the_smoothing() {
        let mut track = RemoteTrack::default();
        // 25 ticks a second, one unit in each.
        for tick in 0..500 {
            let arrival = 1_000_000 + u64::from(tick) * 40_000;
            let pose = Pose {
                pos: [tick as f32, 0.0, 0.0],
                dir: 0.0,
            };
            track.push(pose, life::ALIVE, tick, arrival);
            if tick > 10 {
                let behind = tick as f32 - track.sample(arrival).pos[0];
                assert!((1.0..4.0).contains(&behind), "{tick}: {behind}");
            }
        }
    }

    /// The server goes on during a long frame of the client; its messages then come all at once.
    #[test]
    fn a_long_frame_leaves_nobody_behind() {
        const FRAME_US: u64 = 16_667;
        // Whole ticks, so that frames and ticks keep their order.
        let stalls = [1, 2, 4, 5, 7, 8, 9, 20, 60];
        for (stall_ticks, in_two_frames) in stalls.into_iter().flat_map(|s| [(s, false), (s, true)])
        {
            let stall_us = stall_ticks * 2 * FRAME_US;
            let (mut remote, mut own) = (RemoteTrack::default(), OwnTrack::default());
            let start = 1_000_000;
            let (mut now, mut tick) = (start, 0);
            let mut latest = Pose::default();
            let mut shown = [0.0; 2];
            // One unit in each tick. How far both are behind the server in this frame, in ticks.
            let mut frame = |length_us: u64| {
                now += length_us;
                let is_split = in_two_frames && length_us > FRAME_US;
                let taken = now - if is_split { length_us / 2 } else { 0 };
                while start + u64::from(tick) * TICK_US <= taken {
                    latest.pos[0] = tick as f32;
                    remote.push(latest, life::ALIVE, tick, now);
                    own.push(latest, life::ALIVE, tick, now);
                    tick += 1;
                }
                let present = (now - start) as f32 / TICK_US as f32;
                let places = [remote.sample(now), own.sample(now)];
                let places = places.map(|pose| pose.pos[0]);
                let is_new = now < start + 1_000_000;
                for who in [0, 1] {
                    let step = places[who] - shown[who];
                    assert!(
                        is_new || step >= 0.0,
                        "{stall_ticks}, {who}: back by {step}"
                    );
                }
                shown = places;
                places.map(|place| present - place)
            };
            let mut most_behind = |lengths: &[u64]| {
                lengths.iter().fold([0.0_f32; 2], |most, &length| {
                    let behind = frame(length);
                    [0, 1].map(|who| most[who].max(behind[who]))
                })
            };
            let second = [FRAME_US; 60];
            most_behind(&second);
            let before = most_behind(&second);
            // Again and again, so that it would add up.
            for _ in 0..5 {
                most_behind(&[stall_us]);
                most_behind(&second);
            }
            most_behind(&second);
            let after = most_behind(&second);
            for who in [0, 1] {
                let more = after[who] - before[who];
                // The first message of all may have been late by one frame, which is half a tick.
                let is_kept = (-0.51..0.1).contains(&more);
                assert!(
                    is_kept,
                    "{stall_ticks}, {in_two_frames}, {who}: {before:?} {after:?}"
                );
            }
        }
    }

    /// After four seconds of an even walk the network or the server changes for good. Two seconds
    /// later nobody stands still, and nobody is shown later than this network needs.
    #[test]
    fn the_clock_follows_the_network_and_the_server() {
        const FRAME_US: u64 = 16_667;
        for (what, delay_before, delay_after, stop) in [
            ("slower", 30_000, 230_000, 0),
            ("faster", 230_000, 30_000, 0),
            ("a stop of the server", 30_000, 30_000, 500_000),
            ("steady", 100_000, 100_000, 0),
        ] {
            let change = 4_000_000;
            let mut track = RemoteTrack::default();
            let (mut tick, mut shown) = (0, 0.0);
            for frame in 1..720 {
                let now = frame * FRAME_US;
                loop {
                    let even = u64::from(tick) * TICK_US;
                    let (stop, delay) = match even <= change {
                        true => (0, delay_before),
                        false => (stop, delay_after),
                    };
                    if even + stop + delay > now {
                        break;
                    }
                    let pose = Pose {
                        pos: [tick as f32, 0.0, 0.0],
                        dir: 0.0,
                    };
                    track.push(pose, life::ALIVE, tick, now);
                    tick += 1;
                }
                let next = track.sample(now).pos[0];
                let step = next - shown;
                // As in C++, the first messages of somebody are shown without delay.
                let is_new = now < 1_000_000;
                assert!(is_new || step >= 0.0, "{what}, {frame}: back by {step}");
                if now > change + 2_000_000 + delay_after {
                    // Half a tick in each frame.
                    assert!((0.3..0.7).contains(&step), "{what}, {frame}: {step}");
                    let then = (next * TICK_US as f32) as u64 + stop;
                    let late = (now - delay_after).saturating_sub(then);
                    assert!(late < DELAY_US + 40_000, "{what}, {frame}: {late}");
                }
                shown = next;
            }
        }
    }

    /// What an uneven network needs is not given back.
    #[test]
    fn late_messages_keep_their_reserve() {
        let mut track = RemoteTrack::default();
        let mut shown = 0.0;
        // Four frames in each tick. Every twelfth message is 100 ms late, and those after it with it.
        let mut waiting = VecDeque::new();
        for frame in 0..2400_u32 {
            let now = 1_000_000 + u64::from(frame) * TICK_US / 4;
            if frame % 4 == 0 {
                let tick = frame / 4;
                let late = if tick % 12 == 6 { 100_000 } else { 0 };
                waiting.push_back((tick, now + late));
            }
            while let Some(&(tick, arrival)) = waiting.front()
                && arrival <= now
            {
                waiting.pop_front();
                let pose = Pose {
                    pos: [tick as f32, 0.0, 0.0],
                    dir: 0.0,
                };
                track.push(pose, life::ALIVE, tick, now);
            }
            let next = track.sample(now).pos[0];
            // After the first seconds everybody moves by a quarter in each frame.
            let step = next - shown;
            assert!(frame < 400 || (0.2..0.4).contains(&step), "{frame}: {step}");
            shown = next;
        }
    }

    #[test]
    fn the_own_jump_is_smooth() {
        let mut track = LocalTrack::default();
        let mut shown = 57.0;
        // As the server sends it: up to 16 steps in a tick. Four frames in each.
        for frame in 0..80_u32 {
            let tick = (frame / 4) as f32;
            let height = 57.0 + tick * (16.0 - 0.8 * tick);
            let pose = Pose {
                pos: [0.0, 0.0, height],
                dir: 0.0,
            };
            let now = 1_000_000 + u64::from(frame) * 8_333;
            let next = track.follow(pose, life::ALIVE, now).pos[2];
            assert!((next - shown).abs() < 5.0, "{frame}: {shown} {next}");
            shown = next;
        }
    }

    /// Shows the poses that arrived with their ticks at a time.
    type Track<'a> = &'a mut dyn FnMut(&[(u32, Pose)], u64) -> Pose;

    /// How a walk of one unit in each tick is shown, after two seconds to settle: the largest
    /// difference of a picture's step from the even one, as a part of it, and how far it is behind,
    /// in milliseconds. `late_us` is for how long the network keeps each message.
    fn walk(fps: u64, late_us: impl Fn(u32) -> u64, track: Track) -> [f32; 2] {
        let at = |tick: u32| Pose {
            pos: [tick as f32, 0.0, 0.0],
            dir: 0.0,
        };
        let start = 1_000_000;
        let (mut tick, mut shown) = (0, 0.0);
        let mut worst = [0.0_f32; 2];
        for frame in 0..fps * 12 {
            let now = start + frame * 1_000_000 / fps;
            let mut news = vec![];
            while start + u64::from(tick) * TICK_US + late_us(tick) <= now {
                news.push((tick, at(tick)));
                tick += 1;
            }
            let next = track(&news, now).pos[0];
            if frame > fps * 2 {
                let even = 1_000_000.0 / fps as f32 / TICK_US as f32;
                let behind = (now - start) as f32 / TICK_US as f32 - next;
                worst[0] = worst[0].max((next - shown - even).abs() / even);
                worst[1] = worst[1].max(behind * TICK_US as f32 / 1000.0);
            }
            shown = next;
        }
        worst
    }

    /// The view follows the own character, so every unevenness of it shakes the whole picture.
    #[test]
    fn the_own_walk_is_even() {
        for fps in [20, 24, 29, 30, 60, 120] {
            // Up to 16 ms later than the first message, as in a wireless network.
            let late = |tick: u32| 20_000 + u64::from(tick.wrapping_mul(2_654_435_761) >> 18);
            let mut own = OwnTrack::default();
            let [uneven, behind] = walk(fps, late, &mut |news, now| {
                for &(tick, pose) in news {
                    own.push(pose, life::ALIVE, tick, now);
                }
                own.sample(now)
            });
            let (mut before, mut latest) = (LocalTrack::default(), Pose::default());
            let [uneven_before, behind_before] = walk(fps, late, &mut |news, now| {
                latest = news.last().map_or(latest, |&(_, pose)| pose);
                before.follow(latest, life::ALIVE, now)
            });
            println!(
                "{fps} fps: {uneven:.3}, {behind:.0} ms; before {uneven_before:.3}, {behind_before:.0} ms"
            );
            assert!(uneven < 0.1, "{fps} fps: {uneven}");
            assert!(behind < behind_before + 25.0, "{fps} fps: {behind} ms");
        }
    }

    #[test]
    fn the_own_character_does_not_glide_through_a_teleport_or_a_new_life() {
        let pose = |x| Pose {
            pos: [x, 0.0, 0.0],
            dir: 0.0,
        };
        let mut track = OwnTrack::default();
        let mut now = 1_000_000;
        for tick in 0..10 {
            now += TICK_US;
            track.push(pose(tick as f32), life::ALIVE, tick, now);
            track.sample(now);
        }
        track.push(pose(100.0), life::ALIVE, 10, now + TICK_US);
        assert_eq!(track.sample(now + TICK_US), pose(100.0));
        track.push(pose(101.0), life::DEAD, 11, now + 2 * TICK_US);
        assert_eq!(track.sample(now + 2 * TICK_US), pose(101.0));
    }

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
