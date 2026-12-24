//! Lets characters walk against, over and off the objects of the maps from all sides, without a
//! jump, with the rules of the port and with those of C++. There a step onto something low throws
//! characters up, some who push never get away, and some fall through the ground. In the port nobody
//! is thrown up or below the ground, and only three of these walks end stuck.

use std::f32::consts::{FRAC_PI_4, FRAC_PI_6, TAU};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::movement::{
    Mount, MoveInput, MoveState, StepWorld, Support, SupportSource, Surroundings, height, radius,
    standing_height, step,
};
use asciicker_sim::server::testing::Recorded;

struct Land {
    /// First with the rules of the port, then with those of C++.
    maps: [Arc<dyn Surroundings>; 2],
    water: f32,
}

struct Walk {
    end: MoveState,
    /// Whether something threw the character up.
    is_thrown: bool,
    support: Option<Support>,
}

/// What became of the walks with one of the two rules.
#[derive(Default, Debug)]
struct Outcome {
    thrown: Vec<String>,
    /// And not on a mesh there.
    below_ground: Vec<String>,
    /// None of 8 ways leads away.
    stuck: Vec<String>,
}

/// A map with the bounds of its meshes: `[west, east, south, north]`.
fn load(map: Option<&str>) -> (Land, Vec<[f32; 4]>) {
    let map = map.map(str::to_string);
    let choice = MapChoice {
        map,
        ..Default::default()
    };
    let loaded = load_map(&choice, &Progress::default()).expect("map");
    let instances = loaded.world.instances.iter();
    let meshes = instances.filter(|instance| matches!(instance, RuntimeInstance::Mesh { .. }));
    let bounds = meshes
        .map(|mesh| std::array::from_fn(|i| mesh.bbox()[i] as f32))
        .collect();
    let map: Arc<dyn Surroundings> = Arc::new(MapSurroundings::new(
        &loaded.terrain,
        &loaded.world,
        &loaded.meshes,
    ));
    let maps = [map.clone(), Arc::new(Recorded(map))];
    let water = loaded.map.water;
    (Land { maps, water }, bounds)
}

impl Land {
    /// Pushes towards `angle` for some steps, with a jump at the start if wanted.
    fn walk(
        &self,
        rules: usize,
        from: &MoveState,
        angle: f32,
        force: f32,
        steps: u64,
        jump: bool,
    ) -> Walk {
        let mut walk = Walk {
            end: from.clone(),
            is_thrown: false,
            support: None,
        };
        for i in 1..=steps {
            let input = MoveInput {
                force: [angle.cos() * force, angle.sin() * force, 0.0],
                jump: jump && i == 1,
                ..Default::default()
            };
            let around = StepWorld {
                map: &*self.maps[rules],
                blocks: &[],
                sphere: None,
                water: self.water,
                time_us: i * 15_000,
            };
            let (next, result) = step(&walk.end, &input, Mount::None, &around);
            walk.is_thrown |= !input.jump && is_thrown(&walk.end, &next);
            walk.end = next;
            walk.support = result.support;
        }
        walk
    }

    /// Whether so many of 8 ways lead away.
    fn has_ways(&self, rules: usize, from: &MoveState, count: usize) -> bool {
        let leads_away = |i: &u8| {
            let angle = f32::from(*i) * FRAC_PI_4;
            let end = self.walk(rules, from, angle, 1.0, 60, false).end;
            distance(&end, from.pos) > 1.0
        };
        (0..8).filter(leads_away).take(count).count() == count
    }
}

/// Whoever slides up something steep turns speed ahead into speed upwards. Nobody gets more than
/// that.
fn is_thrown(before: &MoveState, after: &MoveState) -> bool {
    // Both speeds in the measure of the body, squared.
    let ahead = |speed: f32| (speed * 0.1495 / radius(Mount::None)).powi(2);
    let upwards = |speed: f32| (speed * 2.0 / height(Mount::None)).powi(2);
    let speed = |state: &MoveState| state.vel[0].hypot(state.vel[1]);
    let had = ahead(speed(before) + 0.9) + upwards(before.vel[2]);
    let has = ahead(speed(after)) + upwards(after.vel[2]);
    let is_faster_upwards = after.vel[2] > before.vel[2].max(0.0) + 0.1;
    is_faster_upwards && has > had
}

fn distance(state: &MoveState, [x, y, _]: [f32; 3]) -> f32 {
    (state.pos[0] - x).hypot(state.pos[1] - y)
}

/// `gaps` is how many of the walks end in a gap that is narrower than the body, where the port
/// still holds them.
fn check([port, cpp]: &[Outcome; 2], gaps: usize) {
    assert!(port.thrown.is_empty());
    assert!(port.stuck.len() <= gaps);
    assert!(port.below_ground.is_empty());
    assert!(cpp.stuck.len() > 50, "the walks do not show the faults");
}

/// Walks to, over and off about `count` of the meshes from 16 sides.
fn walk_over_meshes(land: &Land, meshes: &[[f32; 4]], count: usize) -> [Outcome; 2] {
    let walks = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let outcomes = Mutex::new([Outcome::default(), Outcome::default()]);
    let walk = || {
        while let index = next.fetch_add(meshes.len().div_ceil(count), Ordering::Relaxed)
            && let Some([west, east, south, north]) = meshes.get(index)
        {
            let middle = [(west + east) / 2.0, (south + north) / 2.0];
            let half = [(east - west) / 2.0, (north - south) / 2.0];
            for side in 0..16 {
                let angle = (side as f32 + index as f32 * 0.3) * TAU / 16.0;
                let (sin, cos) = angle.sin_cos();
                let away = (half[0] * cos).abs() + (half[1] * sin).abs() + 4.0;
                // Not all of them walk to the middle.
                let beside = (side % 5 - 2) as f32 * 0.4 * half[0].min(half[1]);
                let start = [
                    middle[0] - cos * away - sin * beside,
                    middle[1] - sin * away + cos * beside,
                ];
                let z = standing_height(&*land.maps[0], start, height(Mount::None));
                let Some(z) = z.filter(|z| *z >= land.water) else {
                    continue;
                };
                let start = MoveState::standing([start[0], start[1], z]);
                // Other places are inside of something.
                if !land.has_ways(0, &start, 4) {
                    continue;
                }
                walks.fetch_add(1, Ordering::Relaxed);
                let force = if side % 2 == 0 { 1.0 } else { 0.6 };
                for rules in 0..2 {
                    let Walk {
                        end,
                        is_thrown,
                        support,
                    } = land.walk(rules, &start, angle, force, 150, false);
                    let is_stuck = !land.has_ways(rules, &end, 1);
                    let [x, y, z] = end.pos;
                    let ground = land.maps[0].ground_below(x.into(), y.into());
                    let is_on_mesh = support.is_some_and(|s| s.source == SupportSource::Mesh);
                    let what = format!(
                        "{:?} towards {angle} to {:?}, ground {ground:?}, on {support:?}",
                        start.pos, end.pos
                    );
                    let outcome = &mut outcomes.lock().unwrap()[rules];
                    if is_thrown {
                        outcome.thrown.push(what.clone());
                    }
                    if !is_on_mesh && ground.is_some_and(|ground| z < ground - 1.0) {
                        outcome.below_ground.push(what.clone());
                    }
                    if is_stuck {
                        outcome.stuck.push(what);
                    }
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(walk);
        }
    });
    let walks = walks.into_inner();
    let outcomes = outcomes.into_inner().unwrap();
    for (rules, outcome) in ["port", "C++"].iter().zip(&outcomes) {
        println!("{walks} walks, rules of the {rules}: {outcome:#?}");
    }
    outcomes
}

#[test]
fn walks_on_the_original_map() {
    let (land, meshes) = load(None);
    let outcomes = walk_over_meshes(&land, &meshes, 40);
    check(&outcomes, 2);
    assert!(!outcomes[1].thrown.is_empty());
    // It begins on a cliff.
    assert_eq!(outcomes[1].below_ground.len(), 1);

    // Where walks of the C++ game from one place to the next ended for ever.
    for (stuck, before) in [
        ([126.632, 103.297, 160.694], [37.26, 48.96]),
        ([126.632, 103.488, 161.355], [37.26, 48.96]),
        ([37.51, 48.88, 109.73], [0.0, 15.0]),
        ([37.55, 48.87, 110.53], [0.0, 15.0]),
        ([128.51, -96.72, 114.04], [135.42, -92.17]),
        ([128.26, -96.55, 114.51], [135.96, -91.56]),
        ([143.57, -103.39, 114.26], [37.31, 49.27]),
        ([-85.746, -104.932, 81.766], [-84.887, -106.431]),
    ] {
        let state = MoveState::standing(stuck);
        let after_jump = land.walk(0, &state, 0.0, 0.0, 100, true).end;
        let back = (before[1] - stuck[1]).atan2(before[0] - stuck[0]);
        for turn in [-FRAC_PI_6, 0.0, FRAC_PI_6] {
            for from in [&state, &after_jump] {
                for force in [1.0, 0.6] {
                    let end = land.walk(0, from, back + turn, force, 200, false).end;
                    let way = distance(&end, stuck);
                    assert!(way > 5.0, "{:?} towards {}: {way}", from.pos, back + turn);
                }
            }
        }
    }
}

#[test]
fn walks_on_the_campus_and_in_the_town() {
    for (map, gaps) in [
        ("a3d/numabe/sbu_work.a3d", 0),
        ("a3d/numabe_town/output.a3d", 1),
    ] {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        if !assets.join(map).exists() {
            println!("NOT RUN: {map} is missing");
            continue;
        }
        let (land, meshes) = load(Some(map));
        check(&walk_over_meshes(&land, &meshes, 40), gaps);
    }
}
