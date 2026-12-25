//! The renderer of the map editor. `web/classic/compare.mjs` compares its pictures with those of
//! the C++ renderer of the editor, which is a later one than the one compared here.

#[path = "common/golden.rs"]
#[allow(dead_code)]
mod golden;

use std::path::Path;
use std::time::Duration;

use asciicker_engine::classic_view::ClassicView;
use asciicker_engine::render::types::AnsiCell;

const SIZE: [u32; 2] = [120, 60];
const NOW: Duration = Duration::from_secs(1);

/// Two maps from many places, near and far. `scripts/cp437_reference/record_views.sh` records
/// what C++ shows there.
#[test]
fn pictures_are_those_of_cpp() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = tempfile::tempdir().expect("folder");
    let sprites = folder.path().join("sprites.a3d");
    let bytes = golden::read_gz("classic_views/sprites.a3d.gz");
    std::fs::write(&sprites, bytes).expect("map");
    let recorded = golden::read_gz("classic_views/views.cells.gz");
    let mut recorded = recorded.as_slice();

    let mut loaded = (String::new(), None);
    let mut wrong = Vec::new();
    for row in golden::read_table("classic_views/views.txt") {
        let name = &row[0];
        let [x, y, z, yaw, zoom] = std::array::from_fn(|i| golden::number::<f32>(&row[i + 1]));
        let [perspective, columns, rows] =
            std::array::from_fn(|i| golden::number::<u32>(&row[i + 6]));
        let (expected, rest) = recorded.split_at((3 * columns * rows) as usize);
        recorded = rest;

        // The maps and most sprites come from the runtime.
        let is_sprites = name == "sprites";
        let map = if is_sprites {
            sprites.clone()
        } else {
            root.join(name)
        };
        let needed = root.join("assets/more_sprites/player-body.xp");
        if !map.is_file() || is_sprites && !needed.is_file() {
            eprintln!("NOT COMPARED with the runtime: {name}, see scripts/fetch_assets.sh");
            continue;
        }
        if loaded.0 != *name {
            let map = map.to_str().expect("path");
            let mut view = ClassicView::load(map, None, Duration::ZERO).expect("map");
            view.bake_shadows(usize::MAX);
            loaded = (name.clone(), Some(view));
        }
        let view = loaded.1.as_mut().expect("loaded");
        view.set_camera([x, y, z], yaw, zoom, perspective != 0);
        let cells = view.render([columns, rows], false, Duration::ZERO);
        let differing = cells
            .iter()
            .zip(expected.chunks(3))
            .filter(|(cell, expected)| [cell.gl, cell.fg, cell.bk] != **expected)
            .count();
        println!("{}: {differing} cells differ", row.join(" "));
        if differing > 0 {
            wrong.push(row.join(" "));
        }
    }
    assert!(recorded.is_empty(), "the recording has other views");
    assert!(wrong.is_empty(), "other pictures than C++: {wrong:#?}");
}

fn picture(view: &mut ClassicView) -> Vec<AnsiCell> {
    view.render(SIZE, false, NOW).to_vec()
}

#[test]
fn an_editor_can_look_at_and_change_what_is_shown() {
    let map = "../ORIGINALGAMEgame_map_y8.a3d";
    let mut view = ClassicView::load(map, None, NOW).expect("map");
    // The more of the map is seen, the more shadows are.
    let [x, y, height] = view.camera().pos;
    view.set_camera([x, y, height], 45.0, 0.3, false);
    let unshaded = picture(&mut view);
    let pending = view.bake_shadows(1);
    assert!(pending > 0);
    assert_eq!(view.bake_shadows(pending), 0);
    let whole = picture(&mut view);
    assert_ne!(whole, unshaded);

    let small = view.render(SIZE, true, NOW).to_vec();
    assert_ne!(small, whole, "there is no minimap");

    // What is seen at a cell is there.
    let ground = view.ground([x, y]);
    let height = ground
        .mesh
        .or(ground.terrain)
        .expect("the map starts on land") as f32;
    for perspective in [false, true] {
        view.set_camera([x, y, height], 45.0, 0.0, perspective);
        assert_eq!(view.camera().zoom, 1.0);
        picture(&mut view);
        let cell = [60, 30];
        let seen = view.pick(cell).expect("in the picture").pos;
        let [column, row, _] = view.project(seen).expect("ahead");
        assert!(
            (column - 60).abs() <= 1 && (row - 30).abs() <= 1,
            "{column} {row}"
        );
    }
    assert_eq!(view.pick([120, 0]), None);

    // Meshes can be hidden.
    let cells = (0..SIZE[1] as i32).flat_map(|y| (0..SIZE[0] as i32).map(move |x| [x, y]));
    let whole = picture(&mut view);
    let mesh = cells.filter_map(|cell| view.pick(cell)?.mesh).next();
    let mesh = mesh.expect("a mesh in the picture");
    let count = view.show_meshes(&mesh.name, false);
    assert!(count > 0);
    assert_ne!(picture(&mut view), whole);
    assert_eq!(view.show_meshes(&mesh.name, true), count);
    assert_eq!(picture(&mut view), whole);

    // Sprites can be added.
    let sprite = Path::new("assets/sprites/player-0000.xp");
    let above = [x, y, height + 60.0];
    let number = view.add_preview(sprite, above, 0.0).expect("sprite");
    assert_ne!(picture(&mut view), whole);
    view.remove_preview(number);
    assert_eq!(picture(&mut view), whole);
    assert_eq!(view.add_preview(sprite, above, 0.0), Ok(number));
    assert!(
        view.add_preview(Path::new("nothing.xp"), above, 0.0)
            .is_err()
    );
}
