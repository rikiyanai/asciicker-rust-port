//! The town of Numabe, which `scripts/fetch_numabe.sh` gets: loading it and its trains,
//! compared with the C++ `numabe` engine. `scripts/cp437_reference/record_trains.sh` records
//! the places of the trains in `golden/trains.txt.gz`.

#[path = "common/cells.rs"]
mod cells;

use std::path::{Path, PathBuf};
use std::time::Instant;

use asciicker_engine::asset_loader::a3d_terrain::A3dTerrain;
use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::terrain::patch_runtime::RuntimePatch;
use asciicker_engine::terrain::shadow::{LIGHT_DIR, update_terrain_dark};
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::a3d::Map;

const TOWN: &str = "a3d/numabe_town/output.a3d";

fn town_file() -> Option<PathBuf> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(TOWN);
    if !file.is_file() {
        eprintln!("NOT RUN: {TOWN} is missing, see scripts/fetch_numabe.sh");
        return None;
    }
    Some(file)
}

#[test]
fn the_town_is_complete_and_its_trains_run_on_time() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if town_file().is_none() {
        return;
    }
    let choice = MapChoice {
        map: Some(TOWN.into()),
        ..Default::default()
    };
    let start = Instant::now();
    let town = load_map(&choice, &Progress::default()).expect("map");
    println!("loaded in {:.1?}", start.elapsed());

    assert_eq!(town.terrain.patch_count, 263_940);
    assert_eq!(town.world.instances.len(), 3646);
    assert_eq!(town.map.start.pos, [1787.0215, 1559.0159, 1434.2943]);
    assert_eq!(town.map.markers.len(), 30);
    assert_eq!(town.sprites.len(), 0, "the map shows no signs");
    for instance in &town.world.instances {
        if let RuntimeInstance::Mesh { mesh_id, .. } = instance {
            assert!(
                town.meshes.loaded.contains_key(mesh_id),
                "no mesh {mesh_id}"
            );
        }
    }

    let recorded = cells::read_gz(&root.join("tests/golden/trains.txt.gz"));
    let recorded = String::from_utf8(recorded).expect("text");
    let lines: Vec<Vec<f64>> = recorded
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            line.split(' ')
                .map(|n| n.parse().expect("number"))
                .collect()
        })
        .collect();
    let mut compared = 0;
    for quarter in (0..=640).step_by(5) {
        let clock = quarter as f64 / 4.0;
        let expected: Vec<_> = lines.iter().filter(|line| line[0] == clock).collect();
        let actual = town.trains.cars_at(clock);
        assert_eq!(actual.len(), expected.len(), "cars after {clock} s");
        for ((mesh, tm), expected) in actual.iter().zip(expected) {
            let car = ["7100_mc", "7200_m", "7300_tc"][expected[2] as usize];
            assert_eq!(*mesh, format!("tokyu_7000_{car}.akm"));
            let columns = tm.chunks(4).flat_map(|column| &column[..3]);
            for (actual, expected) in columns.zip(&expected[3..]) {
                assert!(
                    (actual - expected).abs() < 1e-4,
                    "after {clock} s {mesh} is at {tm:?} instead of {expected:?}"
                );
            }
            compared += 1;
        }
    }
    assert_eq!(compared, lines.len());
    println!("{compared} places of cars agree");
}

/// Not a check: prints how long the parts of loading and the queries take.
#[test]
#[ignore = "measures"]
fn measure_the_town() {
    let Some(file) = town_file() else { return };
    let step = |name: &str, start: Instant| println!("{name}: {:.1?}", start.elapsed());

    let start = Instant::now();
    let map = Map::read(&std::fs::read(&file).expect("file")).expect("map");
    step("reading the file", start);
    let start = Instant::now();
    let terrain = RuntimeTerrain::build_from_parsed(&A3dTerrain::from_file(map.patches));
    step("building the terrain", start);
    let bytes = terrain.patch_count * size_of::<RuntimePatch>();
    println!("patches: {} MB", bytes / 1_000_000);
    drop(terrain);

    let choice = MapChoice {
        map: Some(TOWN.into()),
        ..Default::default()
    };
    let start = Instant::now();
    let mut town = load_map(&choice, &Progress::default()).expect("map");
    step("load_map", start);
    let start = Instant::now();
    let (world, meshes) = (&town.world, &town.meshes.loaded);
    update_terrain_dark(
        &mut town.terrain,
        world,
        meshes,
        &town.sprites,
        LIGHT_DIR,
        || (),
    );
    step("shadows", start);

    let start = Instant::now();
    let mut hits = 0;
    for i in 0..1_000_000 {
        let [x, y] = [i % 1000, i / 1000].map(|i| 1287.0 + i as f64);
        hits += u32::from(town.terrain.interpolate_height(x, y).is_some());
    }
    println!("{hits} of a million heights: {:.1?}", start.elapsed());
}
