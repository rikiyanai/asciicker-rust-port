//! A map with the sprites that only the map editor offers, see `scripts/fetch_assets.sh`.

use std::fs;
use std::path::{Path, PathBuf};

use asciicker_engine::maps::MapChoice;
use asciicker_engine::maps::load::{Progress, load_without_shadows};
use asciicker_sim::a3d::{Instance, Map};

/// Deletes the map at the end.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn the_game_loads_a_map_with_all_of_them() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let entries = fs::read_dir(assets.join("more_sprites"));
    let names = entries.into_iter().flatten().flatten();
    let names: Vec<_> = names
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    let map = fs::read(assets.join("a3d/numabe/minimal_2x2.a3d"));
    let (Ok(map), false) = (map, names.is_empty()) else {
        eprintln!("NOT RUN: run scripts/fetch_assets.sh first");
        return;
    };
    let mut map = Map::read(&map).expect("map");
    map.instances = (names.iter())
        .map(|name| Instance::Sprite {
            sprite_name: name.clone(),
            pos: [8.0, 8.0, 100.0],
            yaw: 0.0,
            anim: 0,
            frame: 0,
            reps: [0; 4],
            flags: 3,
            story_id: -1,
        })
        .collect();
    let file = format!("asciicker_more_sprites_{}.a3d", std::process::id());
    let file = Temporary(std::env::temp_dir().join(file));
    fs::write(&file.0, map.write().expect("map")).expect("file");

    let choice = MapChoice {
        map: Some(file.0.display().to_string()),
        ..MapChoice::default()
    };
    let (loaded, _) = load_without_shadows(&choice, &Progress::default()).expect("map");
    let missing: Vec<_> = (names.iter())
        .filter(|name| !loaded.sprites.contains_key(*name))
        .collect();
    assert!(missing.is_empty(), "not loaded: {missing:?}");
    assert!(names.len() >= 71, "{} sprites", names.len());
}
