//! Uses the panels and the map as somebody with a mouse and a keyboard does.

use std::path::Path;

use asciicker_editor::assets::Library;
use asciicker_editor::canvas::Cell;
use asciicker_editor::session::Editor;
use asciicker_editor::tools::Mode;
use asciicker_editor::widgets::{Input, Key};
use asciicker_editor::window::Request;
use asciicker_editor::workbench::{Workbench, sidebar_width};
use asciicker_editor::world::{position, story_id};
use asciicker_sim::a3d::Instance;

const CELL: i32 = 10;
/// Columns and rows of the window.
const SIZE: [i32; 2] = [120, 90];
/// A place on the map beside the panels, in pixels.
const MAP: [f32; 2] = [800.0, 450.0];

struct User {
    bench: Workbench,
    input: Input,
}

/// The editor with its first map, seen from above, or nothing without the assets.
fn user() -> Option<User> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if !assets.join("meshes/Cube.akm").exists() {
        eprintln!("skipped: run scripts/fetch_assets.sh first");
        return None;
    }
    let mut editor = Editor::new(Library::new(&assets));
    editor.view.pitch = 90.0;
    editor.view.yaw = 0.0;
    let input = Input {
        size: SIZE,
        cell: [CELL; 2],
        ..Input::default()
    };
    let mut user = User {
        bench: Workbench::new(editor),
        input,
    };
    user.frame();
    Some(user)
}

impl User {
    fn frame(&mut self) {
        self.input.time += 0.1;
        self.bench.frame(self.input.clone());
        self.input.keys.clear();
        self.input.text.clear();
        self.input.wheel = 0.0;
    }

    fn move_to(&mut self, at: [f32; 2]) {
        self.input.mouse = Some(at);
        self.frame();
    }

    fn click_at(&mut self, at: [f32; 2]) {
        self.move_to(at);
        self.input.left = true;
        self.frame();
        self.input.left = false;
        self.frame();
        self.input.time += 1.0;
    }

    fn drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        self.move_to(from);
        self.input.left = true;
        self.frame();
        for step in 1..=5 {
            let part = step as f32 / 5.0;
            self.move_to([0, 1].map(|i| from[i] + (to[i] - from[i]) * part));
        }
        self.input.left = false;
        self.frame();
        self.input.time += 1.0;
    }

    fn press(&mut self, key: Key) {
        self.input.keys.push(key);
        self.frame();
    }

    /// Middle of a text in pixels.
    fn find(&self, text: &str) -> Option<[f32; 2]> {
        (0..SIZE[1] as usize).find_map(|y| self.find_in(text, y, 0))
    }

    /// Click something in a window beside the sidebar.
    fn press_in_window(&mut self, text: &str) {
        self.frame();
        let first = sidebar_width(&self.input) as usize;
        let at = (0..SIZE[1] as usize).find_map(|y| self.find_in(text, y, first));
        self.click_at(at.unwrap_or_else(|| panic!("no {text:?}:\n{}", self.screen())));
    }

    fn find_in(&self, text: &str, y: usize, first: usize) -> Option<[f32; 2]> {
        let text: Vec<u32> = text.chars().map(u32::from).collect();
        let row = self
            .bench
            .canvas()
            .cells()
            .chunks(SIZE[0] as usize)
            .nth(y)?;
        let row: Vec<u32> = row.iter().map(|c| c.map_or(0, |c| c.glyph)).collect();
        let mut places = row[first..].windows(text.len());
        let x = first + places.position(|part| part == text)?;
        let x = (x as f32 + text.len() as f32 / 2.0) * CELL as f32;
        Some([x, (y as f32 + 0.5) * CELL as f32])
    }

    /// Scroll the sidebar until a text is there.
    fn scroll_to(&mut self, text: &str) -> [f32; 2] {
        self.move_to([50.0, 500.0]);
        self.input.wheel = 1000.0;
        self.frame();
        for _ in 0..200 {
            self.frame();
            self.frame();
            if let Some(at) = self.find(text) {
                return at;
            }
            self.input.wheel = -2.0;
        }
        panic!("no {text:?} in the sidebar:\n{}", self.screen());
    }

    fn click(&mut self, text: &str) {
        let at = self.scroll_to(text);
        self.click_at(at);
    }

    /// What the window shows, for failures.
    fn screen(&self) -> String {
        let canvas = self.bench.canvas();
        let rows = canvas.cells().chunks(SIZE[0] as usize);
        let show = |cell: &Option<Cell>| cell.and_then(|c| u8::try_from(c.glyph).ok());
        let rows = rows.map(|row| {
            let row = row.iter().map(show).map(|c| c.unwrap_or(b' '));
            let row = row.map(|c| if (32..127).contains(&c) { c } else { b'.' });
            String::from_utf8(row.collect()).unwrap()
        });
        rows.collect::<Vec<_>>().join("\n")
    }

    /// Open a tab of the brushes.
    fn click_tab(&mut self, text: &str) {
        let [_, first] = self.scroll_to(" SCULPT ");
        let cell = CELL as f32;
        for row in 0..2 {
            let y = first + row as f32 * cell;
            if let Some([x, _]) = self.find_in(text, (y / cell) as usize, 0) {
                return self.click_at([x, y]);
            }
        }
        panic!("no tab {text:?}:\n{}", self.screen());
    }

    fn undo_all(&mut self) {
        while self.bench.editor.document.history.can_undo() {
            self.bench.editor.undo(0);
        }
    }

    fn heights(&self) -> Vec<u16> {
        let terrain = &self.bench.editor.document.terrain;
        let ids = terrain.ids().into_iter();
        ids.flat_map(|id| terrain.patch(id).height.into_iter().flatten())
            .collect()
    }

    fn painted(&self, bits: u16, value: u16) -> usize {
        let terrain = &self.bench.editor.document.terrain;
        let ids = terrain.ids().into_iter();
        ids.flat_map(|id| terrain.patch(id).visual.into_iter().flatten())
            .filter(|visual| visual & bits == value)
            .count()
    }

    fn instances(&self) -> Vec<Instance> {
        let world = &self.bench.editor.document.world;
        let ids = world.listed_order().into_iter();
        ids.map(|id| world.get(id).clone()).collect()
    }
}

#[test]
fn the_terrain_changes_under_the_mouse() {
    let Some(mut user) = user() else { return };
    let flat = user.heights();
    user.move_to(MAP);
    assert!(!user.bench.hover.heights.is_empty(), "no preview");
    assert!(user.heights() == flat);
    user.drag(MAP, [900.0, 500.0]);
    let raised = user.heights();
    assert!(raised.iter().zip(&flat).any(|(new, old)| new > old));
    assert!(raised.iter().zip(&flat).all(|(new, old)| new >= old));

    user.input.shift = true;
    user.click_at(MAP);
    user.input.shift = false;
    let smooth = user.heights();
    assert!(smooth.iter().max() < raised.iter().max());
    user.bench.editor.undo(0);
    assert!(user.heights() == raised);
    user.bench.editor.undo(0);
    assert!(user.heights() == flat);

    (user.input.ctrl, user.input.shift) = (true, true);
    user.click_at(MAP);
    assert_eq!(user.bench.editor.probe_height, 0xA000);
    assert!(user.bench.tools.probe.is_some());
    user.input.shift = false;
    user.click_at(MAP);
    let terrain = &user.bench.editor.document.terrain;
    let turned = terrain.ids().into_iter();
    assert_eq!(turned.filter(|&id| terrain.patch(id).diag != 0).count(), 1);
}

#[test]
fn patches_come_and_go_with_alt() {
    let Some(mut user) = user() else { return };
    let count = |user: &User| user.bench.editor.document.terrain.len();
    let before = count(&user);
    user.bench.tools.patch_radius = 0.5;
    user.input.alt = true;
    user.click_at(MAP);
    assert_eq!(count(&user), before - 1);
    user.bench.editor.probe_height = 0xA000;
    user.move_to([MAP[0] + 1.0, MAP[1]]);
    assert!(user.bench.hover.new_patch.is_some());
    user.click_at(MAP);
    assert_eq!(count(&user), before);
    user.undo_all();
    assert_eq!(count(&user), before);
    assert_eq!(user.heights().iter().max(), Some(&0xA000));
}

#[test]
fn materials_and_elevation_are_painted() {
    let Some(mut user) = user() else { return };
    user.click_tab(" MAT-id ");
    assert_eq!(user.bench.tools.mode, Mode::Material);
    user.bench.editor.material = 7;
    user.click_at(MAP);
    let count = user.painted(0xff, 7);
    // A circle with a radius of 20.
    assert!((1200..1320).contains(&count), "{count}");
    user.bench.editor.material = 0;
    user.input.ctrl = true;
    user.click_at(MAP);
    user.input.ctrl = false;
    assert_eq!(user.bench.editor.material, 7);

    user.click_tab(" MAT-elev ");
    assert_eq!(user.bench.tools.mode, Mode::Elevation);
    user.click("ELEVATED");
    user.click_at(MAP);
    assert_eq!(user.painted(0x8000, 0x8000), count);

    user.click_tab(" MAT-id ");
    user.click("Clear MAT-elev");
    user.press(Key::Enter);
    assert_eq!(user.painted(0x8000, 0x8000), 0);
    user.undo_all();
    assert_eq!(user.painted(0xff, 7), 0);
}

#[test]
fn meshes_are_placed_selected_moved_and_deleted() {
    let Some(mut user) = user() else { return };
    user.bench.editor.mesh = Some("Cube.akm".into());
    user.click("Activate Mesh Placement");
    user.move_to(MAP);
    let preview = user.bench.hover.instance.clone();
    user.click_at(MAP);
    assert_eq!(user.instances(), [preview.expect("no preview")]);
    user.click_at([600.0, 300.0]);
    assert_eq!(user.instances().len(), 2);

    user.input.shift = true;
    user.drag(MAP, [820.0, 450.0]);
    let picked = user.bench.editor.picked.expect("nothing picked");
    let place = |user: &User| position(user.bench.editor.document.world.get(picked));
    let moved = place(&user);
    user.input.shift = false;
    user.move_to([700.0, 700.0]);
    user.press(Key::Left);
    assert_eq!(place(&user), [moved[0] - 1.0, moved[1], moved[2]]);
    user.input.ctrl = true;
    user.press(Key::Up);
    assert_eq!(place(&user)[2], moved[2] + 1.0);
    user.input.ctrl = false;
    for _ in 0..3 {
        user.bench.editor.undo(0);
    }
    // 20 pixels are 2 units.
    let back = place(&user);
    assert!(
        (moved[0] - back[0] - 2.0).abs() < 1e-6,
        "{moved:?} {back:?}"
    );

    user.input.shift = true;
    user.drag([500.0, 200.0], [900.0, 600.0]);
    user.input.shift = false;
    assert_eq!(user.bench.editor.selection.len(), 2);
    user.click("Delete Selected");
    assert_eq!(user.instances(), []);
    user.bench.editor.undo(0);
    user.input.ctrl = true;
    user.click_at(MAP);
    assert_eq!(user.instances().len(), 1);
    user.input.ctrl = false;
    user.click("Leave Mesh Placement");
    user.frame();
    assert_eq!(user.bench.tools.mode, Mode::Sculpt);
}

#[test]
fn sprites_items_generators_and_stories() {
    let Some(mut user) = user() else { return };
    user.bench.editor.set_sprite(Some("enemygen.xp".into()));
    user.click_tab(" SPRITE ");
    user.click_tab(" ITEM ");
    user.click("Heavy Weapon");
    user.click_at(MAP);
    let item = user.instances();
    assert!(matches!(item[..], [Instance::Item { .. }]), "{item:?}");

    user.click_tab(" ENEMY ");
    user.bench.editor.view.pitch = 30.0;
    user.click_at([650.0, 350.0]);
    assert_eq!(user.bench.editor.document.generators.len(), 1);
    user.input.ctrl = true;
    // The sprite stands on its place.
    user.click_at([650.0, 340.0]);
    user.input.ctrl = false;
    assert_eq!(user.bench.editor.document.generators.len(), 0);

    user.bench.editor.view.pitch = 90.0;
    user.click_tab(" STORY ");
    let field = user.scroll_to("story_id");
    user.click_at([field[0] - 90.0, field[1]]);
    for _ in 0..2 {
        user.press(Key::Backspace);
    }
    user.input.text = "42".into();
    user.press(Key::Enter);
    user.click_at(MAP);
    assert_eq!(story_id(&user.instances()[0]), 42);
    user.bench.editor.undo(0);
    assert_eq!(story_id(&user.instances()[0]), -1);
}

#[test]
fn materials_and_palettes_change_in_single_steps() {
    let Some(mut user) = user() else { return };
    let material = |user: &User| user.bench.editor.document.materials[1];
    user.bench.editor.material = 1;
    let old = material(&user);
    let [_, y] = user.scroll_to("FG %");
    user.drag([20.0, y], [100.0, y]);
    let dimmed = material(&user);
    assert_ne!(dimmed, old);
    user.bench.editor.undo(0);
    assert_eq!(material(&user), old);
    assert!(!user.bench.editor.document.history.can_undo());

    let [_, y] = user.scroll_to("Hide Raw Cells");
    let cell = |shade: usize| [(7.5 + shade as f32) * CELL as f32, y + CELL as f32];
    user.click_at(cell(3));
    let painted = material(&user);
    assert_eq!(painted.cells[0][3].gl, b'#');
    assert_eq!(painted.cells[0][3].fg, [51, 77, 102]);
    assert_eq!(painted.cells[0][4], old.cells[0][4]);
    user.drag(cell(3), cell(11));
    let ramp = material(&user);
    assert_ne!(ramp.cells[0][5], old.cells[0][5]);
    assert_eq!(ramp.cells[0][11], old.cells[0][11]);
    user.undo_all();
    assert_eq!(material(&user), old);

    user.click("Palette");
    let [_, y] = user.scroll_to("Expand Palette");
    let before = user.bench.editor.document.palettes[0].colors;
    user.drag([10.0, y - 20.0], [150.0, y - 20.0]);
    assert_ne!(user.bench.editor.document.palettes[0].colors, before);
    user.bench.editor.undo(0);
    assert_eq!(user.bench.editor.document.palettes[0].colors, before);
}

#[test]
fn files_are_saved_asked_about_loaded_and_merged() {
    let Some(mut user) = user() else { return };
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("workbench");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("saved.a3d");
    user.bench.editor.path = Some(path.clone());

    user.click("VIEW");
    user.click("SAVE AS");
    user.press_in_window(" SAVE ");
    assert!(path.exists(), "not saved");
    user.click("SAVE AS");
    user.press_in_window(" SAVE ");
    user.press_in_window(" OVERWRITE  ");
    user.frame();
    assert!(user.find("OVERWRITE").is_none(), "{}", user.screen());

    let count = user.bench.editor.document.terrain.len();
    user.click(" NEW ");
    user.press_in_window(" OK ");
    assert_ne!(user.bench.editor.document.terrain.len(), count);
    user.bench.editor.path = Some(path.clone());
    user.click(" LOAD ");
    user.press_in_window("saved.a3d");
    user.press_in_window(" LOAD ");
    assert_eq!(user.bench.editor.document.terrain.len(), count);

    user.bench.editor.view.pos[0] = 1000.0;
    user.click(" MERGE ");
    user.press_in_window("saved.a3d");
    assert!(user.bench.editor.merging.is_some());
    let at = user.find("CANCEL").expect("no CANCEL");
    user.click_at([at[0] - 80.0, at[1]]);
    assert_eq!(user.bench.editor.document.terrain.len(), 2 * count);
    assert!(user.bench.editor.merging.is_none());

    user.click(" TERM++ ");
    assert_eq!(user.bench.requests, [Request::Play]);
}

#[test]
fn the_view_follows_the_mouse() {
    let Some(mut user) = user() else { return };
    let view = |user: &User| user.bench.editor.view;
    let before = view(&user);
    user.move_to(MAP);
    user.input.wheel = 1.0;
    user.frame();
    assert_eq!(view(&user).zoom, before.zoom * 1.1);
    // Over the sidebar it scrolls that.
    user.move_to([50.0, 500.0]);
    user.input.wheel = 1.0;
    user.frame();
    assert_eq!(view(&user).zoom, before.zoom * 1.1);

    user.bench.editor.view = before;
    user.move_to(MAP);
    user.input.middle = true;
    user.frame();
    user.move_to([MAP[0] + 50.0, MAP[1]]);
    user.input.middle = false;
    user.frame();
    assert!((view(&user).pos[0] - before.pos[0] + 5.0).abs() < 1e-4);
    user.input.right = true;
    user.frame();
    user.move_to([MAP[0] + 50.0, MAP[1] - 100.0]);
    user.input.right = false;
    user.frame();
    assert_eq!(view(&user).pitch, 80.0);
    assert_eq!(user.bench.editor.selection.len(), 0);
}

#[test]
fn commands_use_the_mouse_too() {
    let (Some(mut user), Some(mut other)) = (user(), user()) else {
        return;
    };
    let [from, to] = [MAP, [900.0, 500.0]];
    user.drag(from, to);
    let pixels = |at: [f32; 2]| at.map(|v| v as i32);
    other.bench.drag(pixels(from), pixels(to), 5);
    while other.bench.is_faked() {
        other.frame();
    }
    assert!(user.heights() == other.heights());

    let at = other.scroll_to("PURGE");
    other.bench.click(pixels(at));
    while other.bench.is_faked() {
        other.frame();
    }
    assert!(!other.bench.editor.document.history.can_undo());
}
