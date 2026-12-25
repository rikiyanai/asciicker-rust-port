//! The shadows on the ground of every map of the CP437 runtime, compared with those that C++
//! computes. `scripts/cp437_reference/record_map_shadows.sh` records them in
//! `golden/cp437_shadows`, two maps with items that C++ refuses without these;
//! `tests/numabe_town.rs` does the same for the town of Numabe.

#[path = "common/golden.rs"]
#[allow(dead_code)]
mod golden;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_map};
use asciicker_engine::terrain::shadow::{LIGHT_DIR, update_terrain_dark};

/// Maps that are compared at the same time.
const THREADS: usize = 4;

/// The shadows of patches by where these are.
type Shadows = BTreeMap<[i32; 2], u64>;

fn recorded(name: &str) -> Shadows {
    let bytes = golden::read_gz(name);
    let (patches, rest) = bytes.as_chunks::<16>();
    assert!(rest.is_empty(), "{name}");
    let shadows: Shadows = patches
        .iter()
        .map(|patch| {
            let number = u128::from_le_bytes(*patch);
            (
                [number as i32, (number >> 32) as i32],
                (number >> 64) as u64,
            )
        })
        .collect();
    assert_eq!(
        shadows.len(),
        patches.len(),
        "{name}: a patch is there twice"
    );
    shadows
}

/// Says what was compared, and whether it is all as in C++.
fn compare(map: &str, has_items: bool, expected: &Shadows) -> (String, bool) {
    let choice = MapChoice {
        map: Some(map.into()),
        ..Default::default()
    };
    let loaded = load_map(&choice, &Progress::default());
    let mut loaded = loaded.unwrap_or_else(|e| panic!("{map}: {e}"));
    if !has_items {
        let (world, meshes) = (&mut loaded.world, &loaded.meshes.loaded);
        world.instances.retain(|instance| !instance.is_item());
        world.fit_mesh_bounds(meshes);
        let (terrain, sprites) = (&mut loaded.terrain, &loaded.sprites);
        update_terrain_dark(terrain, world, meshes, sprites, LIGHT_DIR, || ());
    }
    let mut actual = Shadows::new();
    loaded.terrain.for_each_patch(|patch| {
        actual.insert([patch.x, patch.y], patch.dark);
    });
    let is_same_ground = actual.keys().eq(expected.keys());
    let wrong: Vec<_> = expected
        .iter()
        .filter_map(|(at, dark)| Some((at, actual.get(at)? ^ dark)))
        .filter(|(_, differing)| *differing != 0)
        .collect();
    let count = |cells: &mut dyn Iterator<Item = u64>| cells.map(u64::count_ones).sum::<u32>();
    let mut report = format!(
        "{map}: {} patches of {}, {} cells in the dark, {} wrong",
        expected.len(),
        actual.len(),
        count(&mut expected.values().copied()),
        count(&mut wrong.iter().map(|(_, differing)| *differing)),
    );
    for (at, differing) in wrong.iter().take(5) {
        report += &format!("\n  {at:?}: {differing:016x}");
    }
    (report, is_same_ground && wrong.is_empty())
}

#[test]
fn shadows_of_every_map_are_those_of_cpp() {
    let mut maps = Vec::new();
    for (engine, folder) in [("top", "a3d"), ("numabe", "a3d/numabe")] {
        let recordings = golden::golden("cp437_shadows").join(engine);
        for entry in std::fs::read_dir(recordings).expect("recordings") {
            let path = entry.expect("recording").path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            let has_items = !name.ends_with(".without_items");
            let map = format!("{folder}/{}.a3d", name.trim_end_matches(".without_items"));
            let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
            if assets.join(&map).is_file() {
                maps.push((map, has_items, format!("cp437_shadows/{engine}/{name}.gz")));
            } else {
                eprintln!("NOT RUN: {map} is missing, see scripts/fetch_assets.sh");
            }
        }
    }
    maps.sort();
    let (count, left, wrong) = (maps.len(), Mutex::new(maps), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                loop {
                    let Some((map, has_items, recording)) = left.lock().unwrap().pop() else {
                        return;
                    };
                    let (report, is_same) = compare(&map, has_items, &recorded(&recording));
                    println!("{report}");
                    if !is_same {
                        wrong.lock().unwrap().push(map);
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{count} maps compared, not as in C++: {wrong:?}"
    );
}
