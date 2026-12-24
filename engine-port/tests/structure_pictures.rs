//! Writes pictures of all structures beside characters, as the game draws them, for people to
//! judge. They are not compared with anything.
//!
//! `STRUCTURE_PICTURES=folder cargo test --test structure_pictures -- --ignored`

#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::path::{Path, PathBuf};

use asciicker_engine::actors::items::{HeldPreview, WorldItem, WorldItems, show_items};
use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::{PlacedMeshes, render_pipeline_system};
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use asciicker_engine::render::types::AnsiCell;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_engine::ui::data::OwnedItem;
use asciicker_engine::ui::inventory::{self, InventoryLayout};
use asciicker_engine::ui::{UiCells, UiState, pickup};
use asciicker_sim::catalog::{self, STRUCTURES};
use bevy::prelude::*;
use image::{Rgb, RgbImage};

const SIZE: [u32; 2] = [90, 52];
/// Pixels of a cell.
const CELL: u32 = 12;

/// A structure, its place counted from the middle of the picture, and its quarter turns.
type Piece = (&'static str, [f32; 3], u8);

struct Picture {
    name: String,
    yaw: f32,
    pieces: Vec<Piece>,
    /// Place and facing.
    people: Vec<([f32; 3], f32)>,
    riders: Vec<([f32; 3], f32)>,
    /// Shown as before it is placed.
    preview: Option<Piece>,
    /// Lies on the ground, not placed.
    lying: Option<Piece>,
}

fn picture(name: &str, yaw: f32, pieces: Vec<Piece>, people: Vec<([f32; 3], f32)>) -> Picture {
    Picture {
        name: name.to_string(),
        yaw,
        pieces,
        people,
        riders: Vec::new(),
        preview: None,
        lying: None,
    }
}

fn house(has_roof: bool) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = [[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0]]
        .map(|[x, y]| ("yy_pillar", [x, y, 0.0], 0))
        .to_vec();
    pieces.extend([
        ("yy_doorway", [0.0, -6.0, 0.0], 0),
        ("yy_wall", [6.0, 0.0, 0.0], 1),
        ("yy_wall", [0.0, 6.0, 0.0], 0),
        ("yy_wall", [-6.0, 0.0, 0.0], 1),
    ]);
    if has_roof {
        let places = [[-6.0, -6.0], [2.0, -6.0], [-6.0, 2.0], [2.0, 2.0]];
        pieces.extend(places.map(|[x, y]| ("yy_slab", [x, y, 128.0], 0)));
    }
    pieces
}

fn pictures() -> Vec<Picture> {
    let mut pictures = Vec::new();
    for structure in STRUCTURES.iter() {
        let slug = structure.item.slug;
        // The same thing in all four turns, with somebody in front of each.
        let turns = if structure.block().is_directed { 4 } else { 1 };
        let mut pieces = Vec::new();
        let mut people = Vec::new();
        for turn in 0..turns {
            let x = (f32::from(turn) - f32::from(turns - 1) / 2.0) * 14.0;
            pieces.push((slug, [x, 0.0, 0.0], turn));
            people.push(([x + 5.5, -6.0, 0.0], 0.0));
        }
        for (view, yaw) in [("front", 0.0), ("corner", 40.0)] {
            pictures.push(Picture {
                lying: Some((slug, [0.0, -12.0, 0.0], 0)),
                ..picture(
                    &format!("{slug}-{view}"),
                    yaw,
                    pieces.clone(),
                    people.clone(),
                )
            });
        }
    }
    let gate = vec![
        ("yy_pillar", [-6.0, 0.0, 0.0], 0),
        ("yy_pillar", [6.0, 0.0, 0.0], 0),
        ("yy_slab", [-4.0, 0.0, 128.0], 0),
        ("yy_slab", [4.0, 0.0, 128.0], 0),
    ];
    let on_and_below = vec![([0.0, 0.0, 144.0], 0.0), ([0.0, -5.0, 0.0], 0.0)];
    pictures.push(picture(
        "pillars-with-slabs",
        20.0,
        gate.clone(),
        on_and_below,
    ));
    for yaw in [20.0, 200.0] {
        pictures.push(picture(
            &format!("house-{yaw}"),
            yaw,
            house(true),
            vec![([0.0, -10.0, 0.0], 180.0)],
        ));
    }
    pictures.push(picture(
        "house-open",
        20.0,
        house(false),
        vec![([0.0, 0.0, 0.0], 0.0), ([0.0, -10.0, 0.0], 180.0)],
    ));
    let mut bridge: Vec<Piece> = [-12.0, 0.0, 12.0]
        .map(|x| ("yy_pillar", [x, 0.0, 0.0], 0))
        .to_vec();
    bridge.extend([-12.0, -4.0, 4.0, 12.0].map(|x| ("yy_slab", [x, 0.0, 128.0], 0)));
    pictures.push(picture(
        "bridge",
        15.0,
        bridge,
        vec![([-2.0, 0.0, 144.0], 90.0), ([6.0, -2.0, 0.0], 0.0)],
    ));
    pictures.push(Picture {
        riders: vec![([6.0, -8.0, 0.0], 90.0)],
        ..picture(
            "rampart",
            15.0,
            vec![
                ("yy_wall", [-12.0, 0.0, 0.0], 0),
                ("yy_doorway", [-4.0, 0.0, 0.0], 0),
                ("yy_wall", [4.0, 0.0, 0.0], 0),
                ("yy_pillar", [10.0, 0.0, 0.0], 0),
                ("yy_wall", [10.0, 6.0, 0.0], 1),
            ],
            vec![([-4.0, -1.0, 0.0], 0.0), ([-4.0, 8.0, 0.0], 0.0)],
        )
    });
    pictures.push(Picture {
        preview: Some(("yy_slab", [4.0, 0.0, 128.0], 0)),
        ..picture(
            "preview",
            20.0,
            gate[..3].to_vec(),
            vec![([4.0, -6.0, 0.0], 180.0)],
        )
    });
    // In the hand: where it will stand.
    pictures.extend(STRUCTURES.iter().map(|structure| {
        let slug = structure.item.slug;
        Picture {
            preview: Some((slug, [0.0; 3], 0)),
            ..picture(
                &format!("hand-{slug}"),
                20.0,
                vec![(slug, [9.0, 0.0, 0.0], 0)],
                vec![([0.0, -6.0, 0.0], 180.0)],
            )
        }
    }));
    pictures
}

/// Level ground of the map near its start, above the water.
fn level_place(terrain: &RuntimeTerrain) -> [f32; 2] {
    let height = |x: i32, y: i32| terrain.interpolate_height(x.into(), y.into());
    let unevenness = |x: i32, y: i32| {
        let mut heights = Vec::new();
        for dy in (-20..=20).step_by(5) {
            for dx in (-28..=28).step_by(4) {
                heights.push(height(x + dx, y + dy)?);
            }
        }
        let low = heights.iter().copied().fold(f64::INFINITY, f64::min);
        let high = heights.iter().copied().fold(0.0, f64::max);
        (low > 6.0).then_some(high - low)
    };
    let along = || (-300..300).step_by(10);
    let places = along().flat_map(|y| along().map(move |x| [x, y]));
    let level = places.filter_map(|[x, y]| Some(([x, y], unevenness(x, y)?)));
    let ([x, y], _) = level.min_by(|a, b| a.1.total_cmp(&b.1)).expect("land");
    [x as f32, y as f32]
}

fn save(path: &Path, grid: &AsciiCellGrid) {
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/cp437_12x12.png");
    let font = image::open(font).expect("font").to_rgba8();
    let is_masked = font.pixels().any(|pixel| pixel[3] < 255);
    let [width, height] = [grid.width, grid.height];
    let picture = RgbImage::from_fn(width * CELL, height * CELL, |x, y| {
        let (glyph, fg, bg) = grid.cell_at(x / CELL, height - 1 - y / CELL);
        let glyph = u32::from(glyph) % 256;
        let pixel = font.get_pixel(glyph % 16 * CELL + x % CELL, glyph / 16 * CELL + y % CELL);
        let is_set = if is_masked { pixel[3] } else { pixel[0] } > 127;
        let [r, g, b, _] = if is_set { fg } else { bg };
        Rgb([r, g, b])
    });
    picture.save(path).expect("picture");
}

/// What the panels are drawn on: the cells of the last picture of the world.
fn panels_over(grid: &AsciiCellGrid) -> UiCells {
    let color = |rgba: [u8; 4]| {
        let [r, g, b] = [rgba[0], rgba[1], rgba[2]].map(|v| (v as f32 / 51.0).round() as u8);
        16 + 36 * r + 6 * g + b
    };
    let cells = (0..grid.char_indices.len()).map(|i| AnsiCell {
        fg: color(grid.fg_colors[i]),
        bk: color(grid.bg_colors[i]),
        gl: grid.char_indices[i] as u8,
        spare: 0,
    });
    UiCells::from_cells(grid.width, cells.collect())
}

fn copy(grid: &AsciiCellGrid) -> AsciiCellGrid {
    AsciiCellGrid {
        char_indices: grid.char_indices.clone(),
        fg_colors: grid.fg_colors.clone(),
        bg_colors: grid.bg_colors.clone(),
        ..*grid
    }
}

/// The item strip and the inventory with all structures. The proposed sheets are shown beside those
/// that the game uses.
fn write_panels(folder: &Path, world: &World) {
    let read = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/sprites/{name}.xp"));
        let sheet = parse_xp(&std::fs::read(path).expect("sheet")).expect("sheet");
        SpriteAtlas::from_xp(&sheet).expect("sheet")
    };
    let now: Vec<_> = STRUCTURES.iter().map(|s| read(s.item.sprite)).collect();
    let proposed = STRUCTURES.iter().map(|s| {
        let name = s.proposed_sheet.as_deref().unwrap_or(s.item.sprite);
        read(name)
    });
    let proposed: Vec<_> = proposed.collect();
    let grid = world.resource::<AsciiCellGrid>();
    for (name, sheets) in [("strip", &now), ("strip-proposed", &proposed)] {
        for (part, sheets) in sheets.chunks(4).enumerate() {
            let mut cells = panels_over(grid);
            pickup::paint(&mut cells, 0, &sheets.iter().collect::<Vec<_>>(), Some(1));
            let mut grid = copy(grid);
            cells.present(&mut grid);
            save(&folder.join(format!("{name}-{part}.png")), &grid);
        }
    }
    let ui = UiState {
        scene_shift: UiState::INVENTORY_WIDTH,
        ..default()
    };
    let layout = InventoryLayout::new(grid.height as i32, &ui);
    let items = STRUCTURES.iter().zip(1..).map(|(structure, id)| OwnedItem {
        id,
        label: structure.item.slug.to_string(),
        is_equipped: false,
        is_mount: false,
        sprite: structure.item.sprite.to_string(),
    });
    let items: Vec<_> = items.collect();
    for (focus, sheet) in now.iter().enumerate() {
        let mut cells = panels_over(grid);
        inventory::list(&mut cells, &layout, &items, focus, Some(sheet));
        let mut grid = copy(grid);
        cells.present(&mut grid);
        let slug = STRUCTURES[focus].item.slug;
        save(&folder.join(format!("inventory-{slug}.png")), &grid);
    }
}

#[test]
#[ignore = "writes pictures to the folder STRUCTURE_PICTURES"]
fn write_pictures() {
    let folder = PathBuf::from(std::env::var_os("STRUCTURE_PICTURES").expect("a folder"));
    let mut world = scene::load();
    scene::remove_items(&mut world);
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    // The game knows the sheets by their names without the extension.
    let sprites = &mut world.resource_mut::<SpriteRegistry>().loaded;
    for structure in STRUCTURES.iter() {
        let name = structure.item.sprite;
        let sheet = sprites.remove(&format!("{name}.xp"));
        sprites.extend(sheet.map(|sheet| (name.to_string(), sheet)));
    }
    world.init_resource::<WorldItems>();
    world.init_resource::<HeldPreview>();
    world.init_resource::<PlacedMeshes>();
    let place = level_place(world.resource::<RuntimeTerrain>());
    println!("at {place:?}");
    let ground = world
        .resource::<RuntimeTerrain>()
        .interpolate_height(place[0].into(), place[1].into())
        .expect("land") as f32
        * HEIGHT_SCALE as f32;
    let at = |[x, y, z]: [f32; 3]| [place[0] + x, place[1] + y, ground + z];
    let item = |(slug, pos, turn): Piece, is_placed| WorldItem {
        id: 1,
        definition: catalog::structure(slug).expect(slug).item.id,
        pos: at(pos),
        is_placed,
        turn,
    };
    let mut schedule = Schedule::default();
    schedule.add_systems((show_items, render_pipeline_system).chain());
    for picture in pictures() {
        scene::set_view(&mut world, place, picture.yaw, false, 0);
        let pieces = picture.pieces.iter().map(|&piece| item(piece, true));
        let lying = picture.lying.map(|piece| item(piece, false));
        world.resource_mut::<WorldItems>().0 = pieces.chain(lying).collect();
        world.resource_mut::<HeldPreview>().0 = picture.preview.map(|piece| item(piece, false));
        let people = picture.people.iter().map(|person| ("player-0001", person));
        let riders = picture.riders.iter().map(|person| ("wolfie-0001", person));
        for (sheet, &(pos, yaw)) in people.chain(riders) {
            world.resource_mut::<SpriteQueue>().push(SpriteRenderEntry {
                sprite_name: format!("{sheet}.xp"),
                pos: at(pos),
                yaw,
                is_character: true,
                ..default()
            });
        }
        schedule.run(&mut world);
        let path = folder.join(format!("{}.png", picture.name));
        save(&path, world.resource::<AsciiCellGrid>());
    }
    write_panels(&folder, &world);
}
