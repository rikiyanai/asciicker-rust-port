//! What the CP437 runtime needs to have the same blocks as this game: their table and scenes that
//! its own test plays again. `CP437_RUNTIME=<folder>` says where to write them.

use std::fmt::Write as _;
use std::path::PathBuf;

use asciicker_sim::catalog::{self, STRUCTURES};
use asciicker_sim::movement::{Area, Block, Mount, Soup, Surroundings};
use asciicker_sim::server::blocks::{Site, find_place, is_in_reach};

/// Terraces, with nothing east of them.
struct Terraces;

impl Surroundings for Terraces {
    fn collect(&self, _: &Area, _: &mut Soup) {}

    fn terrain_height(&self, x: f32, y: f32) -> Option<f32> {
        (x < 60.0).then(|| 100.0 + 8.0 * (x / 16.0).floor() + 4.0 * (y / 24.0).floor())
    }

    fn ground_below(&self, x: f64, y: f64) -> Option<f32> {
        self.terrain_height(x as f32, y as f32)
    }
}

/// Numbers that look random, and are always the same.
struct Dice(u64);

impl Dice {
    /// From 0 to less than `end`.
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % u64::from(end)) as u32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.below(10_000) as f32 / 10_000.0
    }
}

fn mount(is_riding: bool) -> Mount {
    Mount::from_wire(u8::from(is_riding))
}

/// One line for each time somebody places a block or could take one back.
fn scenes() -> String {
    let mut text = String::new();
    let mut dice = Dice(437);
    for _ in 0..120 {
        text += "new\n";
        let mut blocks: Vec<Block> = Vec::new();
        for id in 0..40u16 {
            let kinds = STRUCTURES.iter();
            let kind = kinds
                .clone()
                .nth(dice.below(kinds.len() as u32) as usize)
                .unwrap();
            let on = blocks
                .get(dice.below(8) as usize)
                .map_or(0.0, |b| b.pos[2] + b.height);
            let player = [
                dice.between(-14.0, 14.0) + if dice.below(12) == 0 { 60.0 } else { 0.0 },
                dice.between(-14.0, 14.0),
                if dice.below(3) == 0 { on } else { 100.0 },
            ];
            let is_riding = dice.below(4) == 0;
            let facing = dice.between(-180.0, 180.0);
            let lift = if dice.below(10) == 0 { 16.0 } else { 0.0 };
            let mut bodies = vec![(player, is_riding)];
            for _ in 0..dice.below(3) {
                let [x, y] = [0, 1].map(|i| player[i] + dice.between(-7.0, 7.0));
                bodies.push(([x, y, player[2]], dice.below(3) == 0));
            }
            let bodies_there: Vec<_> = bodies.iter().map(|&(pos, m)| (pos, mount(m))).collect();
            let site = Site {
                map: &Terraces,
                blocks: &blocks,
                bodies: &bodies_there,
            };
            let block = kind.item.block.as_ref().unwrap();
            let from = (player, mount(is_riding));
            let place = find_place(&site, block, id + 1, from, facing, lift);
            let _ = write!(
                text,
                "place {} {facing:?} {lift:?} {}",
                kind.item.id,
                bodies.len()
            );
            for ([x, y, z], is_riding) in bodies {
                let _ = write!(text, " {x:?} {y:?} {z:?} {}", u8::from(is_riding));
            }
            let (is_placed, [x, y, z], turn) = match &place {
                Some(block) => (1, block.pos, block.turn),
                None => (0, [0.0; 3], 0),
            };
            let _ = writeln!(text, " {is_placed} {x:?} {y:?} {z:?} {turn}");
            blocks.extend(place);
            if !blocks.is_empty() {
                let index = dice.below(blocks.len() as u32) as usize;
                let at = blocks[index].pos;
                let [x, y] = [0, 1].map(|i| at[i] + dice.between(-12.0, 12.0));
                let can = u8::from(is_in_reach(&blocks[index], [x, y, 100.0]));
                let _ = writeln!(text, "take {index} {x:?} {y:?} {can}");
            }
        }
    }
    text
}

fn table() -> String {
    let mut rows = String::new();
    let mut shapes = String::new();
    let mut styles = String::new();
    for structure in STRUCTURES.iter() {
        let item = &structure.item;
        let block = structure.block();
        let (id, slug, sprite) = (item.id, item.slug, item.sprite);
        let (half, height) = (block.half_width, block.height);
        let _ = writeln!(
            rows,
            "\t{{{id}, APPEARANCE_SLOT_KIND_HELD_ITEM, 0, 0, APPEARANCE_CATALOG_GAMEPLAY_PLACEABLE_BLOCK, \
             0, 0, 0.0f, 0.0f, 1, 1, {}, {}, {:?}f, {half:?}f, {height:?}f, \"{slug}\", \
             \"assets/sprites/{sprite}.xp\", \"assets/sprites/{sprite}.xp\", \
             \"assets/meshes/{}.akm\"}}, \\",
            item.break_power, block.durability, block.place_distance, block.mesh
        );
        let parts = block.parts.iter().map(|part| {
            let corners = part.map(|[x, y, z]| format!("{{{x:?}f, {y:?}f, {z:?}f}}"));
            format!("{{{}}}", corners.join(", "))
        });
        let _ = writeln!(
            shapes,
            "\t{{{id}, {}, {}, {half:?}f, {height:?}f, {:?}f, {:?}f, {},\n\t\t{{{}}}}}, // {slug}",
            u8::from(block.is_directed),
            u8::from(block.is_deck),
            block.place_distance,
            block.reach,
            block.parts.len(),
            parts.collect::<Vec<_>>().join(",\n\t\t ")
        );
        for look in item.styles {
            let _ = writeln!(
                styles,
                "\t{{{id}, {}, \"assets/sprites/{}.xp\", \"assets/meshes/{}.akm\"}},",
                look.id,
                look.sprite,
                look.mesh.unwrap()
            );
        }
    }
    format!(
        "// Generated by crates/sim/tests/cp437_blocks.rs of the Rust port from its structures.json.\n\
         // Do not edit: both games have the same blocks. Included by actor_visual_catalog_source.h.\n\
         #pragma once\n#include <stdint.h>\n\n\
         #define APPEARANCE_VISUAL_STYLE_CHEESE {}\n\n\
         // Rows of kAppearanceCatalogItems.\n\
         #define BLOCK_CATALOG_ITEM_ROWS \\\n{rows}\n\
         // What is in the way, and what the mesh shows.\n\
         struct AppearanceCatalogBlockShape\n{{\n\
         \tuint16_t item_definition_id;\n\
         \tuint8_t directed; // turns with who places it\n\
         \tuint8_t deck; // lies on whatever is below any part of it, beside others of its kind\n\
         \tfloat half_width;\n\tfloat height;\n\tfloat place_distance;\n\
         \tfloat reach; // how far above their feet players can put it on something\n\
         \tint part_count;\n\
         \tfloat parts[4][2][3]; // lowest and highest corner, from -1 to 1 across and from 0 to 1 up\n\
         }};\n\n\
         static constexpr AppearanceCatalogBlockShape kAppearanceCatalogBlockShapes[] = {{\n{shapes}}};\n\n\
         // Looks besides that of the item row, chosen by the visual_style_id of an item.\n\
         struct AppearanceCatalogItemStyleDef\n{{\n\
         \tuint16_t item_definition_id;\n\tuint16_t visual_style_id;\n\
         \tconst char* sprite_path;\n\tconst char* world_mesh_path;\n}};\n\n\
         static constexpr AppearanceCatalogItemStyleDef kAppearanceCatalogItemStyles[] = {{\n{styles}}};\n",
        catalog::STYLE_CHEESE
    )
}

#[test]
#[ignore = "writes into the folder CP437_RUNTIME"]
fn write_blocks_of_the_cp437_runtime() {
    let runtime = PathBuf::from(std::env::var_os("CP437_RUNTIME").expect("a folder"));
    let write = |name: &str, text: String| std::fs::write(runtime.join(name), text).expect(name);
    write("server/block_catalog.generated.h", table());
    write("tests/fixtures/placed_blocks.txt", scenes());
}
