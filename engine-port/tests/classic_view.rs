//! The renderer of the map editor. `web/classic/compare.mjs` compares its pictures with C++.

use std::path::Path;
use std::time::Duration;

use asciicker_engine::classic_view::ClassicView;
use asciicker_engine::render::types::AnsiCell;

const SIZE: [u32; 2] = [120, 60];
const NOW: Duration = Duration::from_secs(1);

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
