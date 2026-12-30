//! Moves characters like the server and compares every step with the C++ originals: the
//! CP437 runtime, and numabe for maps that cover a sphere.
//!
//! `golden/cp437_step` and `golden/numabe_sphere` hold the movements in `moves.txt` and
//! what the originals made of them on the same map in `trace.txt.gz`. See `record_step.sh`
//! and `record_sphere.sh` in `scripts/cp437_reference`.

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asciicker_engine::asset_loader::a3d_terrain::parse_terrain_section;
use asciicker_engine::physics::environment::MapSurroundings;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::world::RuntimeWorld;
use asciicker_sim::catalog::CUBE;
use asciicker_sim::movement::spherical::Sphere;
use asciicker_sim::movement::{
    Block, Mount, MoveInput, MoveState, STEP_US, StepResult, StepWorld, Surroundings, step,
};
use asciicker_sim::server::testing::Recorded;

/// The clock of the originals when they recorded the movements.
const START_US: u64 = 1_000_000;
const WATER: f32 = 55.0;

fn number(field: &str) -> f32 {
    field.parse().expect("number")
}

fn numbers(list: &str) -> Vec<f32> {
    list.split(':').map(number).collect()
}

/// A line of `moves.txt`.
struct Movement {
    name: String,
    mount: Mount,
    start: [f32; 3],
    blocks: Vec<Block>,
    /// Number of steps, input and push at the start of every part.
    parts: Vec<(usize, MoveInput, [f32; 2])>,
}

impl Movement {
    fn parse(line: &str, map: &MapSurroundings) -> Self {
        let mut fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() == 5 {
            fields.insert(4, "-");
        }
        let [name, mount, x, y, blocks, parts] = fields[..] else {
            panic!("bad movement {line}");
        };
        let (x, y) = (number(x), number(y));
        let z = map.ground_below(x as f64, y as f64).expect("on terrain");
        let blocks = blocks.split(',').filter(|block| *block != "-");
        let blocks = blocks.enumerate().map(|(i, block)| {
            let block = numbers(block);
            Block {
                item_id: i as u16,
                pos: [x + block[0], y + block[1], z + block[2]],
                half_extent: block[3],
                height: block[4],
                parts: CUBE,
                turn: 0,
            }
        });
        let parts = parts.split(',').map(|part| {
            let mut part = numbers(part);
            part.resize(8, 0.0);
            let input = MoveInput {
                force: [part[1], part[2], part[7]],
                yaw: part[3],
                jump: part[4] != 0.0,
                fly: part[7] != 0.0,
                ..Default::default()
            };
            (part[0] as usize, input, [part[5], part[6]])
        });
        Self {
            name: name.to_string(),
            mount: Mount::from_wire(mount.parse().expect("mount")),
            start: [x, y, z],
            blocks: blocks.collect(),
            parts: parts.collect(),
        }
    }

    /// Do all steps and tell `seen` the state after each, which it may change.
    fn run(
        &self,
        map: &dyn Surroundings,
        sphere: Option<&Sphere>,
        mut seen: impl FnMut(usize, &mut MoveState, &StepResult),
    ) {
        let mut state = MoveState::standing(self.start);
        let mut steps = 0;
        for (count, input, push) in &self.parts {
            state.impulse[0] += push[0];
            state.impulse[1] += push[1];
            for i in 0..*count {
                steps += 1;
                let input = MoveInput {
                    jump: input.jump && i == 0,
                    ..*input
                };
                let world = StepWorld {
                    map,
                    blocks: &self.blocks,
                    sphere,
                    water: WATER,
                    time_us: START_US + steps as u64 * STEP_US,
                };
                let (next, result) = step(&state, &input, self.mount, &world);
                state = next;
                seen(steps, &mut state, &result);
            }
        }
    }
}

/// A folder with recorded movements.
struct Recording {
    dir: PathBuf,
    /// The lines of the trace without comments.
    trace: String,
}

impl Recording {
    fn load(name: &str) -> Self {
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let dir = golden.join(name);
        let file = std::fs::File::open(dir.join("trace.txt.gz")).expect("trace.txt.gz");
        let mut trace = String::new();
        flate2::read::GzDecoder::new(file)
            .read_to_string(&mut trace)
            .expect("trace");
        Self { dir, trace }
    }

    fn lines(&self) -> impl Iterator<Item = &str> {
        self.trace.lines().filter(|line| !line.starts_with('#'))
    }

    fn movements(&self, map: &MapSurroundings) -> Vec<Movement> {
        let moves = std::fs::read_to_string(self.dir.join("moves.txt")).expect("moves.txt");
        let lines = moves.lines().filter(|line| !line.starts_with('#'));
        lines.map(|line| Movement::parse(line, map)).collect()
    }
}

/// Steps that the port does differently on purpose, with the values that differ. The movement goes
/// on from what was recorded, so that everything else is compared.
type Deviations = [(&'static str, usize, &'static [&'static str])];

/// C++ steps up the side of two blocks on each other, onto the covered top of the lower one.
const COVERED_TOP: (&str, usize, &[&str]) = (
    "tower",
    8,
    &["z", "speed z", "contact", "support", "support z"],
);

/// C++ throws those up who step onto a mesh, a block or a rise of the ground.
const LAUNCH: &[&str] = &["speed z", "slope"];

const DEVIATIONS: &Deviations = &[
    COVERED_TOP,
    ("tower", 9, LAUNCH),
    ("stairs_up", 65, LAUNCH),
    ("stairs_wolf", 50, LAUNCH),
    ("inside_block", 32, LAUNCH),
    ("wade", 78, LAUNCH),
    ("wade", 79, LAUNCH),
    ("walk", 87, LAUNCH),
    ("walk", 144, LAUNCH),
    ("wall", 102, LAUNCH),
    ("wall", 117, LAUNCH),
    ("wall", 118, LAUNCH),
    ("wall", 119, LAUNCH),
    ("wall", 120, LAUNCH),
    ("pushed", 63, LAUNCH),
];

/// In how many steps C++ holds somebody who pushes, and the port does not. Only the place is
/// compared in these steps. The movement goes on from what was recorded.
const STUCK: &[(&str, usize)] = &[("slope", 121), ("tall_block", 23), ("wolf_on_blocks", 79)];

/// The state in a line of `cp437_step`.
fn recorded_state(values: &[f64]) -> MoveState {
    let value = |i: usize| values[i] as f32;
    MoveState {
        pos: [0, 1, 2].map(value),
        vel: [3, 4, 5].map(value),
        yaw: value(6),
        facing: value(7),
        walk: values[8] as i32,
        slope: value(9),
        contact: value(10),
        material: values[11] as i32,
        held: 0,
        impulse: [12, 13].map(value),
        snow: None,
        sphere: None,
    }
}

/// Repeat the movements and compare what `describe` makes of the states with the `trace`, but for
/// the given deviations and the number of steps in which C++ holds somebody.
fn compare<'a>(
    movements: &[Movement],
    map: &dyn Surroundings,
    sphere: Option<&Sphere>,
    (deviations, held_steps): (&Deviations, &[(&str, usize)]),
    mut trace: impl Iterator<Item = &'a str>,
    describe: impl Fn(&Movement, &MoveState, &StepResult) -> Vec<(&'static str, f64)>,
) {
    let mut failures = Vec::new();
    let mut exact = 0;
    let mut total = 0;
    for movement in movements {
        let mut failed = false;
        let (mut held, mut stuck) = (0, 0);
        let mut last = movement.start[..2].to_vec();
        movement.run(map, sphere, |steps, state, result| {
            let line = trace.next().expect("the trace ends early");
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields[..2], [&movement.name, &steps.to_string()]);
            let expected: Vec<f64> = fields[2..].iter().map(|v| v.parse().unwrap()).collect();
            let actual = describe(movement, state, result);
            assert_eq!(actual.len(), expected.len());

            total += 1;
            let is_off = |((_, a), e): &((&str, f64), &f64)| (a - **e).abs() > 0.001;
            let off = actual.iter().copied().zip(&expected).filter(is_off);
            let off: Vec<&str> = off.map(|((name, _), _)| name).collect();
            let is_here = |(name, step, _): &&(&str, usize, &[&str])| {
                *name == movement.name && *step == steps
            };
            if let Some((name, _, values)) = deviations.iter().find(is_here) {
                assert_eq!(off, *values, "{name} {steps}");
                *state = recorded_state(&expected);
                return;
            }
            let has_stayed = (0..2).all(|i| (expected[i] - last[i] as f64).abs() < 0.001);
            last = expected[..2].iter().map(|v| *v as f32).collect();
            if !off.is_empty() && has_stayed && held > 0 {
                stuck += 1;
                *state = MoveState {
                    held,
                    ..recorded_state(&expected)
                };
                return;
            }
            held = state.held;
            let mut values = actual.iter().zip(&expected);
            exact += values.clone().all(|((_, a), e)| *a as f32 == *e as f32) as usize;
            let off = values.find(|((_, a), e)| (a - *e).abs() > 0.001);
            if let Some(((name, a), e)) = off
                && !failed
            {
                failed = true;
                failures.push(format!(
                    "{} {steps}: {name} is {a} instead of {e}\n  {actual:?}\n  {expected:?}",
                    movement.name
                ));
            }
        });
        let expected = held_steps.iter().find(|(name, _)| *name == movement.name);
        let expected = expected.map_or(0, |(_, steps)| *steps);
        assert_eq!(stuck, expected, "steps of {}", movement.name);
    }
    assert!(trace.next().is_none(), "the trace goes on");
    println!("{exact} of {total} steps are the same to the last bit");
    let first = &failures[..failures.len().min(12)];
    assert!(
        failures.is_empty(),
        "{} of {} movements differ:\n{}",
        failures.len(),
        movements.len(),
        first.join("\n")
    );
}

#[test]
fn steps_match_the_server_of_the_cp437_runtime() {
    let world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    let map = Arc::new(MapSurroundings::new(
        world.resource::<RuntimeTerrain>(),
        world.resource::<RuntimeWorld>(),
        world.resource::<MeshRegistry>(),
    ));
    let recording = Recording::load("cp437_step");
    let movements = recording.movements(&map);
    let describe = |_: &Movement, state: &MoveState, result: &StepResult| {
        let support = result.support;
        vec![
            ("x", state.pos[0] as f64),
            ("y", state.pos[1] as f64),
            ("z", state.pos[2] as f64),
            ("speed x", state.vel[0] as f64),
            ("speed y", state.vel[1] as f64),
            ("speed z", state.vel[2] as f64),
            ("yaw", state.yaw as f64),
            ("facing", state.facing as f64),
            ("walk counter", state.walk as f64),
            ("slope", state.slope as f64),
            ("contact", state.contact as f64),
            ("material", state.material as f64),
            ("impulse x", state.impulse[0] as f64),
            ("impulse y", state.impulse[1] as f64),
            ("grounded", result.grounded as i32 as f64),
            ("landed", result.landed as i32 as f64),
            ("speed", result.speed as f64),
            ("depth", result.depth as f64),
            ("support", support.map_or(0, |s| s.source as i32) as f64),
            ("support z", support.map_or(0.0, |s| s.z) as f64),
        ]
    };
    let deviations = (DEVIATIONS, STUCK);
    compare(
        &movements,
        &*map,
        None,
        deviations,
        recording.lines(),
        describe,
    );
    // Everything else is the same if the port has the faults of C++ too.
    let deviations = ([COVERED_TOP].as_slice(), [].as_slice());
    compare(
        &movements,
        &Recorded(map),
        None,
        deviations,
        recording.lines(),
        describe,
    );
}

#[test]
fn steps_on_a_sphere_match_the_server_of_numabe() {
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ORIGINALGAMEgame_map_y8.a3d");
    let bytes = std::fs::read(&map).unwrap_or_else(|e| panic!("{}: {e}", map.display()));
    let (terrain, _) = parse_terrain_section(&bytes).expect("terrain section");
    let terrain = RuntimeTerrain::build_from_parsed(&terrain);
    let mut patches = Vec::new();
    terrain.for_each_patch(|patch| patches.push(([patch.x * 8, patch.y * 8], patch.hi)));
    let sphere = Sphere::around_land(patches.into_iter(), WATER).expect("land");

    let recording = Recording::load("numabe_sphere");
    let mut lines = recording.lines();
    let [x, y, z] = sphere.anchor();
    let expected = lines.next().expect("sphere").split_whitespace();
    let expected: Vec<f32> = expected.map(number).collect();
    assert_eq!([sphere.kappa(), x, y, z][..], expected);

    let map = MapSurroundings::new(&terrain, &RuntimeWorld::default(), &MeshRegistry::default());
    let movements = recording.movements(&map);
    let describe = |movement: &Movement, state: &MoveState, result: &StepResult| {
        let pose = state.sphere.expect("on the sphere");
        vec![
            ("x", state.pos[0] as f64),
            ("y", state.pos[1] as f64),
            ("z", state.pos[2] as f64),
            ("speed x", state.vel[0] as f64),
            ("speed y", state.vel[1] as f64),
            ("speed z", state.vel[2] as f64),
            ("yaw", state.yaw as f64),
            ("facing", state.facing as f64),
            ("walk counter", state.walk as f64),
            ("contact", state.contact as f64),
            ("impulse x", state.impulse[0] as f64),
            ("impulse y", state.impulse[1] as f64),
            ("grounded", result.grounded as i32 as f64),
            ("landed", result.landed as i32 as f64),
            ("speed", result.speed as f64),
            ("depth", result.depth as f64),
            ("ground x", pose.ground[0]),
            ("ground y", pose.ground[1]),
            ("ground z", pose.ground[2]),
            ("east x", pose.east[0]),
            ("east y", pose.east[1]),
            ("east z", pose.east[2]),
            (
                "distance",
                sphere.distance(movement.start, state.pos) as f64,
            ),
        ]
    };
    compare(
        &movements,
        &map,
        Some(&sphere),
        ([].as_slice(), &[]),
        lines,
        describe,
    );
}
