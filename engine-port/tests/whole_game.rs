//! The whole game from the map file to the picture, with every part that the program has.

#[path = "common/whole_game.rs"]
mod whole_game;

use std::path::Path;

use asciicker_engine::maps::{CurrentMap, MapChoice};
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::ui::data::{ConnectionState, LocalVitals};
use bevy::prelude::*;

const SIZE: [u32; 2] = [160, 90];

/// The glyph and the colors of every cell.
type Picture = Vec<(u16, [u8; 4], [u8; 4])>;

fn picture(app: &App) -> Picture {
    let grid = app.world().resource::<AsciiCellGrid>();
    let [width, height] = SIZE;
    let cells = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    cells.map(|(x, y)| grid.cell_at(x, y)).collect()
}

fn changed(a: &Picture, b: &Picture) -> usize {
    let changed = a.iter().zip(b).filter(|(a, b)| a != b);
    changed.count() * 100 / a.len()
}

/// Returns what is seen at the start.
fn plays(map: Option<&str>, at: Option<[f32; 2]>) -> Picture {
    let choice = MapChoice {
        map: map.map(str::to_string),
        start: whole_game::start_at(at),
        ..default()
    };
    let mut app = whole_game::begin(choice, SIZE);
    let place = |app: &App| app.world().resource::<LocalVitals>().pos;

    let loaded = app.world().resource::<CurrentMap>();
    if let Some(map) = map {
        assert!(loaded.path.ends_with(map), "{:?}", loaded.path);
    }
    let start = at.unwrap_or([loaded.start.pos[0], loaded.start.pos[1]]);
    assert!(app.world().resource::<ConnectionState>().is_online);
    let before = place(&app);
    let from_start = (before[0] - start[0]).hypot(before[1] - start[1]);
    assert!(from_start < 30.0, "at {before:?}, not at {start:?}");

    let first = picture(&app);
    let black = first.iter().filter(|(_, _, back)| back[..3] == [0; 3]);
    let black = black.count() * 100 / first.len();
    assert!(black < 60, "{black} % of the picture are black");
    let mut glyphs: Vec<_> = first.iter().map(|cell| cell.0).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    assert!(glyphs.len() > 20, "only {} glyphs", glyphs.len());

    whole_game::walk(&mut app);
    for _ in 0..60 {
        app.update();
    }
    let after = place(&app);
    let walked = (after[0] - before[0]).hypot(after[1] - before[1]);
    let changed = changed(&first, &picture(&app));
    println!(
        "{map:?} from {before:?}: {black} % black, {} glyphs",
        glyphs.len()
    );
    println!("walked {walked} to {after:?}, {changed} % of the cells changed");
    assert!(walked > 3.0, "from {before:?} to {after:?}");
    assert!(changed > 20, "only {changed} % of the picture changed");
    first
}

/// `scripts/import_y92_maps.py` makes the second map, which is not in the repository.
#[test]
fn the_original_map_and_an_imported_one_are_played() {
    let original = plays(None, None);
    const MAP: &str = "a3d/castle_island.a3d";
    // The map says to start where one does on the original map.
    const CASTLE: [f32; 2] = [-233.0, 535.0];
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    if !assets.join(MAP).exists() {
        eprintln!("{MAP} is missing");
        return;
    }
    let differs = changed(&original, &plays(Some(MAP), Some(CASTLE)));
    println!("{differs} % of the cells differ between the maps");
    assert!(differs > 20, "the same picture on both maps: {differs} %");
}
