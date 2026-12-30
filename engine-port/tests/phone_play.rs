//! Plays the whole game on each of the featured maps as on a phone in portrait: 48 x 84 cells, 30
//! pictures a second and nothing but fingers. Somebody walks to the first blocks, takes some,
//! places them on each other, runs against them, takes them back and wipes the minimap away.
//!
//! `PHONE_PICTURES=<dir>` writes what the screen shows on the way.

#[path = "common/whole_game.rs"]
#[allow(dead_code)]
mod whole_game;

use std::path::Path;
use std::time::Duration;

use asciicker_engine::actors::items::{HeldPreview, WorldItem, WorldItems};
use asciicker_engine::input::{Intent, Screen, Situation, UiAreas, UiState, UiTarget};
use asciicker_engine::maps::MapChoice;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::assembly::MeshRegistry;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::glide::{Layer, Layers};
use asciicker_engine::ui::data::LocalVitals;
use asciicker_engine::world::RuntimeWorld;
use asciicker_engine::world::instance::RuntimeInstance;
use asciicker_sim::catalog;
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::WindowEvent;
use image::{Rgb, RgbImage};

const SIZE: [i32; 2] = [48, 84];
const FONT: i32 = 24;
const BLOCK: u16 = 420;
const FRAME: Duration = Duration::from_micros(33_333);

struct Phone {
    app: App,
    name: &'static str,
    pictures: usize,
}

impl Phone {
    fn new(name: &'static str, map: &str) -> Self {
        let choice = MapChoice {
            map: Some(map.into()),
            ..default()
        };
        let mut app = whole_game::begin(choice, SIZE.map(|v| v as u32));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .insert_resource(Screen {
                size: SIZE.map(|cells| cells * FONT),
                cells: SIZE,
                font: [FONT; 2],
                origin: [0; 2],
            });
        app.world_mut().resource_mut::<Layers>().is_on = true;
        app.world_mut().resource_mut::<GameCamera>().glides = true;
        let mut phone = Self {
            app,
            name,
            pictures: 0,
        };
        phone.play(30);
        phone
    }

    fn get<R: Resource>(&self) -> &R {
        self.app.world().resource::<R>()
    }

    fn play(&mut self, frames: u32) {
        for _ in 0..frames {
            self.app.update();
        }
    }

    fn wait(&mut self, what: &str, seconds: u32, mut is_true: impl FnMut(&mut Self) -> bool) {
        for _ in 0..seconds * 30 {
            if is_true(self) {
                return;
            }
            self.play(1);
        }
        self.shoot("failure");
        panic!("{}: in vain: {what}, at {:?}", self.name, self.pos());
    }

    fn touch(&mut self, phase: TouchPhase, [x, y]: [i32; 2]) {
        self.app
            .world_mut()
            .write_message(WindowEvent::TouchInput(TouchInput {
                phase,
                position: IVec2::new(x, y).as_vec2(),
                window: Entity::PLACEHOLDER,
                force: None,
                id: 1,
            }));
    }

    /// The pixel in the middle of something of the interface, if it can be hit there.
    fn find(&self, wanted: UiTarget) -> Option<[i32; 2]> {
        let areas = self.get::<UiAreas>();
        let all = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| [x, y]));
        let cells: Vec<_> = all
            .filter(|&cell| areas.hit(cell, |target| target == wanted).is_some())
            .collect();
        let [x, y] = cells.get(cells.len() / 2)?;
        Some([x * FONT + 12, (SIZE[1] - 1 - y) * FONT + 12])
    }

    fn tap(&mut self, what: UiTarget) {
        let place = self.find(what);
        let place = place.unwrap_or_else(|| panic!("{}: no {what:?}", self.name));
        self.touch(TouchPhase::Started, place);
        self.play(2);
        self.touch(TouchPhase::Ended, place);
        self.play(1);
    }

    fn pos(&self) -> [f32; 3] {
        self.get::<LocalVitals>().pos
    }

    fn way_to(&self, place: [f32; 3]) -> [f32; 2] {
        let pos = self.pos();
        [0, 1].map(|i| place[i] - pos[i])
    }

    /// Puts the thumb down above the player, where nothing else is, and pulls it so that the player
    /// goes there, until something is true.
    fn walk(&mut self, place: [f32; 3], what: &str, mut is_there: impl FnMut(&Self) -> bool) {
        const THUMB: [i32; 2] = [500, 700];
        self.touch(TouchPhase::Started, THUMB);
        self.play(1);
        let mut left = 20 * 30;
        while !is_there(self) {
            let [x, y] = self.way_to(place);
            let (sin, cos) = self.get::<Intent>().yaw.to_radians().sin_cos();
            let length = x.hypot(y).max(0.1);
            let [right, up] = [x * cos + y * sin, y * cos - x * sin].map(|v| v / length * 150.0);
            let at = [THUMB[0] + right as i32, THUMB[1] - up as i32];
            self.touch(TouchPhase::Moved, at);
            self.play(1);
            left -= 1;
            if left == 0 {
                self.shoot("failure");
                panic!("{}: in vain: {what}, at {:?}", self.name, self.pos());
            }
        }
        self.touch(TouchPhase::Ended, THUMB);
        self.play(20);
    }

    fn blocks(&self, is_placed: bool) -> Vec<WorldItem> {
        let items = self.get::<WorldItems>().0.iter();
        let is_it = |item: &&WorldItem| item.definition == BLOCK && item.is_placed == is_placed;
        items.filter(is_it).copied().collect()
    }

    /// Nothing hides the player in the middle of the view.
    fn assert_seen(&self) {
        let layers = self.get::<Layers>();
        let middle = (38..52).flat_map(|y| (20..28).map(move |x| y * SIZE[0] as usize + x));
        let is_moving = |i: &usize| matches!(layers.cells[*i], Layer::Moving(_));
        let seen = middle.filter(is_moving).count();
        assert!(seen > 20, "{}: only {seen} cells of the player", self.name);
    }

    fn owned(&self) -> usize {
        self.get::<Situation>().blocks
    }

    fn cells_around(&self, [column, row]: [i32; 2]) -> Vec<(u16, [u8; 4])> {
        let grid = self.get::<AsciiCellGrid>();
        let near = (-3..=3).flat_map(|y| (-4..=4).map(move |x| [column + x, row + y]));
        let near = near.filter(|cell| (0..2).all(|i| (0..SIZE[i]).contains(&cell[i])));
        near.map(|[x, y]| {
            let i = (y * SIZE[0] + x) as usize;
            (grid.char_indices[i], grid.bg_colors[i])
        })
        .collect()
    }

    /// Writes the picture as the shader shows it.
    fn shoot(&mut self, what: &str) {
        let Some(dir) = std::env::var_os("PHONE_PICTURES") else {
            return;
        };
        const CELL: i32 = 12;
        let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/cp437_12x12.png");
        let font = image::open(font).expect("font").to_rgba8();
        let grid = self.get::<AsciiCellGrid>();
        let pixels = self.get::<Layers>().compose(grid, CELL, |grid, i, [x, y]| {
            let glyph = u32::from(grid.char_indices[i]) % 256;
            let at = [glyph % 16 * 12 + x as u32, glyph / 16 * 12 + y as u32];
            let pixel = font.get_pixel(at[0], at[1]);
            let is_set = pixel[0].min(pixel[3]) > 127;
            let color = if is_set {
                grid.fg_colors[i]
            } else {
                grid.bg_colors[i]
            };
            Rgb([color[0], color[1], color[2]])
        });
        let [width, height] = SIZE.map(|cells| (cells * CELL) as u32);
        let picture = RgbImage::from_fn(width, height, |x, y| pixels[(y * width + x) as usize]);
        self.pictures += 1;
        let name = format!("{}-{}-{what}.png", self.name, self.pictures);
        picture.save(Path::new(&dir).join(name)).expect("picture");
    }
}

/// The start, blocks and the minimap of one map.
fn play(name: &'static str, map: &str) {
    let mut phone = Phone::new(name, map);
    phone.shoot("start");
    phone.assert_seen();
    let meshes = &phone.get::<MeshRegistry>().loaded;
    let missing: Vec<_> = phone
        .get::<RuntimeWorld>()
        .instances
        .iter()
        .filter_map(|instance| match instance {
            RuntimeInstance::Mesh { mesh_id, .. } if !meshes.contains_key(mesh_id) => Some(mesh_id),
            _ => None,
        })
        .collect();
    println!(
        "{name}: {} of {} instances have no mesh {:?}",
        missing.len(),
        phone.get::<RuntimeWorld>().instances.len(),
        missing.first()
    );
    for kind in catalog::ITEMS.iter().filter_map(|item| item.block.as_ref()) {
        let mesh = format!("{}.akm", kind.mesh);
        assert!(
            meshes.contains_key(&mesh),
            "{name}: {mesh} is missing, blocks cannot be seen"
        );
    }

    // The first pile is in the first view.
    let distance = |phone: &Phone, item: &WorldItem| {
        let [x, y] = phone.way_to(item.pos);
        x.hypot(y)
    };
    let mut pile = phone.blocks(false);
    pile.sort_by(|a, b| distance(&phone, a).total_cmp(&distance(&phone, b)));
    let pile = pile.first().expect("blocks").pos;
    let cell = phone
        .get::<GameCamera>()
        .project_to_cell(pile)
        .expect("in view");
    println!(
        "{name}: blocks at {cell:?}, {:?} from the start",
        phone.way_to(pile)
    );
    assert!(
        (1..SIZE[0] - 1).contains(&cell[0]) && (1..SIZE[1] - 8).contains(&cell[1]),
        "{cell:?}"
    );

    phone.walk(pile, "reach the blocks", |phone| {
        phone.find(UiTarget::TakeButton).is_some()
    });
    phone.shoot("blocks");
    phone.assert_seen();
    let before = phone.pos();
    for count in 1..=3 {
        phone.tap(UiTarget::TakeButton);
        phone.wait("take a block", 3, |phone| phone.owned() == count);
        phone.play(5);
    }
    assert!(
        (0..2).all(|i| (phone.pos()[i] - before[i]).abs() < 0.5),
        "the buttons walk"
    );
    phone.wait("hold it", 2, |phone| phone.get::<HeldPreview>().0.is_some());
    phone.play(2);
    phone.shoot("holding");
    let place = phone.get::<HeldPreview>().0.unwrap();
    for count in 1..=3 {
        phone.wait("room for it", 3, |phone| phone.get::<Situation>().has_room);
        phone.play(3);
        phone.tap(UiTarget::PlaceButton);
        phone.wait("place it", 3, |phone| phone.blocks(true).len() == count);
        phone.play(5);
    }
    phone.play(10);
    phone.shoot("placed");
    assert_eq!(phone.owned(), 0);
    let placed = phone.blocks(true);
    println!(
        "{name}: placed at {:?}",
        placed.iter().map(|b| b.pos).collect::<Vec<_>>()
    );
    assert!(
        placed.iter().any(|block| block.pos == place.pos),
        "it stands elsewhere"
    );
    let is_stacked = placed.iter().any(|a| {
        placed
            .iter()
            .any(|b| a.pos[..2] == b.pos[..2] && a.pos[2] + 15.0 < b.pos[2])
    });
    assert!(is_stacked, "{name}: not on each other");

    // It can be seen: the same place looks different without it.
    let cell = phone
        .get::<GameCamera>()
        .project_to_cell(place.pos)
        .expect("in view");
    let with = phone.cells_around(cell);

    // It is solid.
    let half = catalog::item(BLOCK)
        .unwrap()
        .block
        .as_ref()
        .unwrap()
        .half_width;
    let mut frames = 0;
    phone.walk(place.pos, "run against it", |_| {
        frames += 1;
        frames > 60
    });
    let [x, y] = phone.way_to(place.pos);
    assert!(
        x.abs().max(y.abs()) > half - 0.1,
        "{name}: walked into the block: {x} {y}"
    );

    phone.shoot("beside");
    for count in 1..=3 {
        phone.wait("a block to take", 3, |phone| {
            matches!(phone.get::<Situation>().block_in_reach, Some((_, true)))
                || phone.find(UiTarget::TakeButton).is_some()
        });
        // What lies there comes first; the strip has the one that stands.
        let stands = phone.get::<Situation>().block_in_reach.unwrap().1;
        if stands {
            phone.tap(UiTarget::TakeButton);
        } else {
            let slots = (0..9)
                .rev()
                .find(|&i| phone.find(UiTarget::PickupSlot(i)).is_some());
            phone.tap(UiTarget::PickupSlot(slots.expect("a strip")));
        }
        phone.wait("take it back", 3, |phone| {
            phone.blocks(true).len() == 3 - count && phone.owned() == count
        });
        phone.play(5);
    }
    phone.shoot("taken-back");
    let cell = phone
        .get::<GameCamera>()
        .project_to_cell(place.pos)
        .expect("in view");
    assert_ne!(
        with,
        phone.cells_around(cell),
        "{name}: nobody sees the blocks"
    );

    // To either side the minimap goes away, and nobody moves.
    for (side, steps) in [("right", [6, 12, 20]), ("left", [-6, -12, -20])] {
        phone.play(30);
        let [before, yaw] = [phone.pos()[0], phone.get::<Intent>().yaw];
        let from = phone.find(UiTarget::Minimap).expect("a minimap");
        phone.touch(TouchPhase::Started, from);
        for step in steps {
            phone.play(1);
            phone.touch(TouchPhase::Moved, [from[0] + step * FONT / 2, from[1] + 10]);
        }
        phone.play(10);
        phone.touch(
            TouchPhase::Ended,
            [from[0] + steps[2] * FONT / 2, from[1] + 10],
        );
        phone.play(10);
        assert!(
            !phone.get::<UiState>().minimap,
            "{name}: it stays when wiped to the {side}"
        );
        assert_eq!(
            [before, yaw],
            [phone.pos()[0], phone.get::<Intent>().yaw],
            "{side} steers"
        );
        phone.shoot(&format!("wiped-{side}"));
        phone.tap(UiTarget::MinimapTab);
        phone.play(1);
        assert!(phone.get::<UiState>().minimap && phone.find(UiTarget::Minimap).is_some());
    }
}

#[test]
fn moon() {
    play("moon", "featured/game_map_y8.a3d");
}

#[test]
fn sbu_campus() {
    play("sbu", "featured/sbu_work.a3d");
}

#[test]
fn numabe() {
    play("numabe", "numabe_town/output.a3d");
}

#[test]
fn sculpture_garden() {
    play("garden", "sculpture_garden.a3d");
}

/// Where players begin, as they first see it, with and without gliding and from all sides.
#[test]
#[ignore = "writes pictures"]
fn first_views() {
    let mut phone = Phone::new("numabe-view", "numabe_town/output.a3d");
    for glides in [true, false] {
        phone.app.world_mut().resource_mut::<Layers>().is_on = glides;
        phone.app.world_mut().resource_mut::<GameCamera>().glides = glides;
        for yaw in [0.0, 90.0, 180.0, -90.0] {
            phone.app.world_mut().resource_mut::<Intent>().yaw = yaw;
            phone.play(10);
            println!(
                "{glides} {yaw} {:?} {:?}",
                phone.pos(),
                phone.get::<GameCamera>().perspective
            );
            phone.shoot(&format!("{glides}-{yaw}"));
        }
    }
    let [x, y, z] = phone.pos();
    for instance in &phone.get::<RuntimeWorld>().instances {
        if let RuntimeInstance::Mesh { mesh_id, bbox, .. } = instance {
            let is_over = bbox[0] - 30.0 < x.into()
                && f64::from(x) < bbox[1] + 30.0
                && bbox[2] - 60.0 < y.into()
                && f64::from(y) < bbox[3] + 10.0;
            if is_over && bbox[5] > f64::from(z) + 30.0 {
                println!("near: {mesh_id} {bbox:.0?}");
            }
        }
    }
}
