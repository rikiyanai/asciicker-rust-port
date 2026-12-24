//! Uses the whole editor without a window: what it shows, what commands do that need the
//! mouse or a picture, and the game in its panel.

use std::io::Read;
use std::path::{Path, PathBuf};

use asciicker_editor::assets::Library;
use asciicker_editor::session::Editor;
use asciicker_editor::widgets::Input;
use asciicker_editor_window::desk::Desk;
use asciicker_engine::game::state::GameState;
use asciicker_sim::a3d::Instance;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::prelude::Entity;
use bevy::window::WindowEvent;

const PIXELS: [u32; 2] = [1200, 800];

fn folder(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

/// The editor with its first map, or nothing without the assets.
fn desk() -> Option<Desk> {
    let assets = folder("../../assets");
    if !assets.join("a3d/game_map_y8.a3d").exists() {
        eprintln!("skipped: run scripts/fetch_assets.sh first");
        return None;
    }
    let editor = Editor::new(Library::new(&assets));
    Some(Desk::new(editor, &assets, PIXELS))
}

/// An empty folder for the files of a test.
fn out(test: &str) -> PathBuf {
    let base = std::env::var_os("EDITOR_OUT").map(PathBuf::from);
    let base = base.unwrap_or_else(|| std::env::temp_dir().join("asciicker-editor-tests"));
    let out = base.join(test);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    out
}

/// What RENDER has answered, in Base64.
fn pictures(answers: &str) -> Vec<&str> {
    let lines = answers.lines().zip(answers.lines().skip(1));
    let pictures = lines.filter(|(line, _)| line.starts_with("[RENDER_DATA_START]"));
    pictures.map(|(_, data)| data).collect()
}

/// RENDER gives the same cells as in C++. See scripts/cp437_reference/record_editor.sh.
#[test]
fn render_shows_what_cpp_shows() {
    let Some(mut desk) = desk() else {
        return;
    };
    let assets = folder("../../assets");
    let mut found = String::new();
    let script = std::fs::read_to_string(folder("tests/scripts/render.txt")).unwrap();
    for line in script.lines().filter(|line| !line.starts_with('#')) {
        let line = line.replace("$ASSETS", assets.to_str().unwrap());
        found += &desk.command(&line).unwrap();
    }
    let golden = std::fs::File::open(folder("tests/golden/render.txt.gz")).unwrap();
    let mut expected = String::new();
    flate2::read::GzDecoder::new(golden)
        .read_to_string(&mut expected)
        .unwrap();
    let (found, expected) = (pictures(&found), pictures(&expected));
    assert_eq!(found.len(), expected.len());
    for (i, (found, expected)) in found.iter().zip(&expected).enumerate() {
        assert_eq!(found.len(), expected.len());
        // Three bytes for a cell are four characters.
        let cells = found
            .as_bytes()
            .chunks(4)
            .zip(expected.as_bytes().chunks(4));
        let wrong = cells.filter(|(found, expected)| found != expected).count();
        // In the first view, turned by exactly 45 degrees, one foreground differs.
        assert!(
            wrong <= usize::from(i == 0),
            "picture {i}: {wrong} wrong cells"
        );
    }
}

/// The renderer puts everything where the editor thinks that it is.
#[test]
fn the_mouse_points_at_what_is_drawn() {
    let Some(mut desk) = desk() else {
        return;
    };
    let editor = &mut desk.bench.editor;
    editor.grid = 0.0;
    // The renderer has only these colors.
    let color = |id: u16| [id / 36, id / 6 % 6, id % 6].map(|v| 51 * v as u8);
    for id in 0..216 {
        editor.document.edit_material(id, |material| {
            for cell in material.cells.as_flattened_mut() {
                cell.gl = b' ';
                cell.bg = color(id as u16);
            }
        });
    }
    let mut commands = Vec::new();
    for y in 40..90 {
        for x in 40..90 {
            let material = (x * 37 + y * 101) % 216;
            commands.push(format!("SET_CELL_MATERIAL {x} {y} {material}"));
        }
    }
    for command in commands {
        desk.command(&command).unwrap();
    }
    for (yaw, pitch) in [(0.0, 90.0), (30.0, 60.0), (-75.0, 30.0)] {
        let view = &mut desk.bench.editor.view;
        (view.yaw, view.pitch, view.zoom) = (yaw, pitch, 64.0);
        view.pos[0] = 64.0;
        view.pos[1] = 64.0;
        desk.frame(Input::default(), Vec::new());
        let cells = desk.frame(Input::default(), Vec::new());
        let [w, h] = desk.size();
        let side = desk.sheet().unwrap().glyph[0] as f32;
        let window = [w, h].map(|v| v as f32 * side);
        let editor = &desk.bench.editor;
        // The color of the material under a point, in cells.
        let expected = |at: [f32; 2]| {
            let mut ray = editor.view.ray(window, at.map(|v| v * side)).unwrap();
            let terrain = &editor.document.terrain;
            let id = terrain.hit(&mut ray)?;
            let [x, y] = [0, 1].map(|i| ray.hit[i].floor() as i32 & 7);
            Some(color(
                terrain.patch(id).visual[y as usize][x as usize] & 0xff,
            ))
        };
        // Right of the panels.
        let places = (2..h - 2).flat_map(|y| (w / 2..w - 2).map(move |x| [x, y]));
        let places: Vec<_> = places.collect();
        let shown = |[x, y]: [i32; 2]| cells[(y * w + x) as usize].bg;
        let matches = |shift: [f32; 2]| {
            let right = places.iter().filter(|&&place| {
                let at = [0, 1].map(|i| place[i] as f32 + 0.5 + shift[i]);
                expected(at).is_some_and(|color| shown(place) == Some(color))
            });
            right.count()
        };
        // Corners are rounded to half a cell, so a cell and a quarter around it have to be of
        // one material to be sure of the color.
        let inside = places.iter().filter_map(|&place| {
            let [x, y] = place.map(|v| v as f32 + 0.5);
            let middle = expected([x, y])?;
            let corners = [[-0.75, -0.75], [0.75, -0.75], [-0.75, 0.75], [0.75, 0.75]];
            let same = |[u, v]: [f32; 2]| expected([x + u, y + v]) == Some(middle);
            corners.into_iter().all(same).then_some((place, middle))
        });
        let inside: Vec<_> = inside.collect();
        let wrong = inside
            .iter()
            .filter(|(place, color)| shown(*place) != Some(*color));
        let wrong: Vec<_> = wrong
            .map(|&(place, color)| (place, color, shown(place)))
            .collect();
        let (all, bad) = (inside.len(), wrong.len());
        assert!(all > 200, "{yaw} {pitch}: only {all} cells");
        assert!(
            bad == 0,
            "{yaw} {pitch}: {bad} of {all}: {:?}",
            &wrong[..bad.min(12)]
        );
        let count = matches([0.0; 2]);
        for shift in [[0.5, 0.0], [-0.5, 0.0], [0.0, 0.5], [0.0, -0.5]] {
            let other = matches(shift);
            assert!(
                other < count,
                "{yaw} {pitch}: {other} at {shift:?}, {count}"
            );
        }
    }
}

/// The lines of the grid are whole and one cell wide, however the view is turned.
#[test]
fn the_grid_is_drawn_along_the_patches() {
    let Some(mut desk) = desk() else {
        return;
    };
    let views = [
        ([64.3, 64.2], 0.0, 90.0, 16.0),
        ([64.3, 64.2], 0.0, 30.0, 20.0),
        ([64.3, 64.2], 45.0, 40.0, 10.0),
        ([64.3, 64.2], -20.0, 60.0, 10.0),
        // The lines are exactly between two cells.
        ([64.0, 64.0], 0.0, 90.0, 10.0),
    ];
    for (i, (pos, yaw, pitch, zoom)) in views.into_iter().enumerate() {
        let view = &mut desk.bench.editor.view;
        (view.yaw, view.pitch, view.zoom) = (yaw, pitch, zoom);
        view.pos[..2].copy_from_slice(&pos);
        let mut picture = |grid| {
            desk.bench.editor.grid = grid;
            desk.frame(Input::default(), Vec::new());
            desk.frame(Input::default(), Vec::new())
        };
        let [without, with] = [picture(0.0), picture(1.0)];
        let [w, h] = desk.size();
        let side = desk.sheet().unwrap().glyph[0] as f32;
        let window = [w, h].map(|v| v as f32 * side);
        let editor = &desk.bench.editor;
        // The patch under a point, in cells.
        let patch = |at: [f32; 2]| {
            let mut ray = editor.view.ray(window, at.map(|v| v * side)).unwrap();
            editor.document.terrain.hit(&mut ray)?;
            Some([0, 1].map(|i| (ray.hit[i] / 8.0).floor() as i32))
        };
        let mut lines = 0;
        for y in 2..h - 2 {
            let mut in_row = 0;
            for x in w / 2..w - 2 {
                let [u, v] = [x, y].map(|v| v as f32);
                // Cells at the end of the map are not marked.
                let corners = [[-0.3, -0.3], [1.3, -0.3], [-0.3, 1.3], [1.3, 1.3]];
                let corners = corners.map(|[a, b]| patch([u + a, v + b]));
                if corners.contains(&None) {
                    continue;
                }
                let sides = [[0.0, 0.5], [1.0, 0.5], [0.5, 0.0], [0.5, 1.0]];
                let [left, right, above, below] = sides.map(|[a, b]| patch([u + a, v + b]));
                let cell = (y * w + x) as usize;
                let is_line = without[cell].bg != with[cell].bg;
                in_row += i32::from(is_line);
                if i < 4 {
                    let expected = left != right || above != below;
                    assert_eq!(is_line, expected, "view {i}, cell {x} {y}");
                }
            }
            lines += i32::from(in_row >= (w / 2 - 2) / 8);
        }
        if i == 4 {
            assert_eq!(lines, h - 4, "rows that show the lines between the columns");
        }
    }
}

#[test]
fn commands_use_the_mouse_and_take_pictures() {
    let Some(mut desk) = desk() else {
        return;
    };
    let out = out("desk");
    let path = |file: &str| out.join(file).to_str().unwrap().replace('\\', "/");
    let map = |desk: &Desk| {
        let terrain = &desk.bench.editor.document.terrain;
        let heights = terrain.ids().into_iter().map(|id| terrain.patch(id).height);
        heights.collect::<Vec<_>>()
    };
    let before = map(&desk);
    let answer = desk
        .command("RUN_MOUSE_DRAG_PROBE 800 400 900 500 20")
        .unwrap();
    assert!(
        answer.contains("[MCP] DragProbeResult: raw_events=23 consumed=23"),
        "{answer}"
    );
    assert_ne!(map(&desk), before, "nothing was sculpted");
    desk.bench.editor.undo(0);
    assert_eq!(map(&desk), before);

    let answer = desk
        .command(&format!("CAPTURE_FRAME {}", path("frame.ppm")))
        .unwrap();
    assert!(answer.contains("CAPTURE_FRAME: 1200x800"), "{answer}");
    let ppm = std::fs::read(path("frame.ppm")).unwrap();
    assert!(ppm.starts_with(b"P6\n1200 800\n255\n"));
    assert_eq!(ppm.len(), 16 + 1200 * 800 * 3);

    desk.command(&format!("CAPTURE_UI_FRAME {}", path("")))
        .unwrap();
    desk.command(&format!("CAPTURE_CLEAN_FRAME {}", path("")))
        .unwrap();
    let read = |file| image::open(path(file)).unwrap().to_rgb8();
    let (with_panels, clean) = (read("ui_frame.png"), read("frame.png"));
    assert_eq!(with_panels.dimensions(), (1200, 800));
    assert_eq!(clean.dimensions(), (1200, 800));
    assert_ne!(with_panels, clean);
    let camera = std::fs::read_to_string(path("frame.camera.json")).unwrap();
    let camera: serde_json::Value = serde_json::from_str(&camera).unwrap();
    assert_eq!(camera["viewport_px"], serde_json::json!([1200, 800]));
    assert_eq!(camera["tm"].as_array().unwrap().len(), 16);
    assert!(!desk.is_done);
    desk.command(&format!("CAPTURE_CLEAN_FRAME_AND_QUIT {}", path("")))
        .unwrap();
    assert!(desk.is_done);
}

/// Every tab can be shown with its pictures.
#[test]
fn panels_have_pictures() {
    let Some(mut desk) = desk() else {
        return;
    };
    let out = out("panels");
    let command = "PLACE_MESH Cube.akm 64 64 41000 1";
    desk.command(command).unwrap();
    for tab in 0..8 {
        desk.bench.tab = tab;
        // The panels ask for pictures in one frame and have them in the next.
        desk.frame(Input::default(), Vec::new());
        desk.frame(Input::default(), Vec::new());
        let folder = out.join(tab.to_string());
        desk.command(&format!("CAPTURE_UI_FRAME {}", folder.display()))
            .unwrap();
        assert!(folder.join("ui_frame.png").exists());
        for picture in &desk.bench.pictures {
            let is_plain = picture.cells.windows(2).all(|pair| pair[0] == pair[1]);
            assert!(!is_plain, "nothing in {:?}", picture.subject);
        }
    }
    assert!(desk.bench.stats.patches > 0 && desk.bench.stats.meshes > 0);
}

#[test]
fn shadows_fall_on_the_terrain() {
    let Some(mut desk) = desk() else {
        return;
    };
    desk.command("PLACE_MESH Cube.akm 64 64 41000 8").unwrap();
    desk.frame(Input::default(), Vec::new());
    let count = |desk: &Desk| {
        let mut count = 0;
        desk.terrain()
            .for_each_patch(|patch| count += patch.dark.count_ones());
        count
    };
    let before = count(&desk);
    desk.bench.cast_shadows = true;
    desk.frame(Input::default(), Vec::new());
    let shadows = count(&desk);
    assert!(shadows > before);
    // They stay when the terrain changes.
    desk.command("STAMP 100 100 4 0.5").unwrap();
    desk.frame(Input::default(), Vec::new());
    assert_eq!(count(&desk), shadows);
}

fn press(key: KeyCode, text: &str, state: ButtonState) -> WindowEvent {
    KeyboardInput {
        key_code: key,
        logical_key: Key::Character(text.into()),
        state,
        text: Some(text.into()),
        repeat: false,
        window: Entity::PLACEHOLDER,
    }
    .into()
}

/// The game plays on the map as it is, and follows its changes.
#[test]
fn the_game_runs_in_a_panel() {
    let Some(mut desk) = desk() else {
        return;
    };
    let walk = desk.command("RUN_TERM_MOVEMENT_PROBE").unwrap();
    assert!(walk.contains("used_player_start=0"), "{walk}");
    let way = walk.split("moved_xy=").nth(1).unwrap();
    let way: f32 = way.split(' ').next().unwrap().parse().unwrap();
    assert!(way > 1.0, "{walk}");

    let answer = desk.command("OPEN_TERMPP").unwrap();
    assert!(answer.contains("Success"), "{answer}");
    let wait = |desk: &mut Desk| {
        for _ in 0..3000 {
            desk.frame(Input::default(), Vec::new());
            let game = desk.game().unwrap();
            if game.state() == GameState::Playing && game.player().hp > 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!(
            "the game does not start: {:?}",
            desk.game().unwrap().state()
        );
    };
    wait(&mut desk);
    for _ in 0..120 {
        desk.frame(Input::default(), Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let start = desk.game().unwrap().player().pos;
    let down = press(KeyCode::KeyW, "w", ButtonState::Pressed);
    desk.frame(Input::default(), vec![down]);
    for _ in 0..20 {
        desk.frame(Input::default(), Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let up = press(KeyCode::KeyW, "w", ButtonState::Released);
    desk.frame(Input::default(), vec![up]);
    let end = desk.game().unwrap().player().pos;
    let way = (end[0] - start[0]).hypot(end[1] - start[1]);
    assert!(way > 1.0, "went from {start:?} to {end:?}");
    let panel = desk.bench.game.as_ref().unwrap();
    let is_plain = panel.cells.windows(2).all(|pair| pair[0] == pair[1]);
    assert!(!is_plain);
    let out = out("game");
    let command = format!("CAPTURE_UI_FRAME {}", out.display());
    desk.command(&command).unwrap();

    // The game follows the map and the player stays there.
    desk.command("SET_WEATHER 3").unwrap();
    desk.command("PLACE_MESH Cube.akm 100 100 41000 1").unwrap();
    desk.frame(Input::default(), Vec::new());
    assert_ne!(desk.game().unwrap().state(), GameState::MainMenu);
    wait(&mut desk);
    let now = desk.game().unwrap().player().pos;
    let way = (end[0] - now[0]).hypot(end[1] - now[1]);
    assert!(way < 4.0, "was at {end:?}, is at {now:?}");
    let count = desk.bench.editor.document.world.listed_order().len();
    assert_eq!(count, 1);

    desk.bench.game = None;
    desk.frame(Input::default(), Vec::new());
    assert!(desk.game().is_none());
}

/// What is about to be merged is shown but not there yet.
#[test]
fn a_merge_is_shown_before_it_is_done() {
    let Some(mut desk) = desk() else {
        return;
    };
    let out = out("merge");
    let map = out.join("other.a3d");
    desk.command("PLACE_MESH Cube.akm 64 64 41000 1").unwrap();
    desk.command(&format!("SAVE_MAP {}", map.display()))
        .unwrap();
    let mut desk = self::desk().unwrap();
    desk.command(&format!("MERGE_OPEN {}", map.display()))
        .unwrap();
    desk.frame(Input::default(), Vec::new());
    assert_eq!(desk.instances(), 1);
    let instances = |desk: &Desk| {
        let world = &desk.bench.editor.document.world;
        let ids = world.listed_order().into_iter();
        ids.filter(|&id| matches!(world.get(id), Instance::Mesh { .. }))
            .count()
    };
    assert_eq!(instances(&desk), 0);
    desk.command("MERGE_CANCEL").unwrap();
    desk.frame(Input::default(), Vec::new());
    assert_eq!(desk.instances(), 0);
}
