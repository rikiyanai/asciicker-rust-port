//! Compares actors, items, blocks, bolts, the rapture and blood with the C++ CP437 runtime.
//! `scripts/cp437_reference/record_looks.sh` writes `golden/cp437_looks`.

#[path = "common/golden.rs"]
mod golden;
#[path = "common/scene.rs"]
mod scene;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use asciicker_engine::actors::items::{HeldPreview, WorldItem, WorldItems, show_items};
use asciicker_engine::actors::sheets::ActorSkins;
use asciicker_engine::actors::shots::{Shots, show_shots};
use asciicker_engine::actors::{Actor, GameTick, Sample, show_actors};
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::camera::GameCamera;
use asciicker_engine::render::effects::Effects;
use asciicker_engine::render::pipeline::{PlacedMeshes, render_pipeline_system};
use asciicker_engine::render::shape_vector::{ShapeVectorConfig, ShapeVectorMode};
use asciicker_engine::render::sprite_atlas::{SpriteAtlas, SpriteRegistry};
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry, is_invisible};
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_sim::appearance::{
    Appearance, ENTRY_EQUIPPED, Entry, Life, Locomotion, Look, Presentation,
};
use asciicker_sim::catalog::{self, item_id, kind, slot};
use asciicker_sim::rapture::timeline;
use asciicker_sim::skins::{Picture, Sheet, Skins};
use bevy::prelude::*;
use golden::{check_frame, number, read_table};

const DIR: &str = "cp437_looks";

/// Tick of all scenes.
const NOW: u32 = 5000;

fn fnv1a(hash: u32, bytes: impl IntoIterator<Item = u8>) -> u32 {
    let step = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    bytes.into_iter().fold(hash, step)
}

const FNV_START: u32 = 0x811c_9dc5;

fn load_sprite<T>(
    stem: &str,
    cut: fn(&asciicker_engine::asset_loader::xp_sprite::XpSprite) -> T,
) -> T {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/sprites");
    let bytes = std::fs::read(format!("{dir}/{stem}.xp")).expect(stem);
    cut(&parse_xp(&bytes).expect(stem))
}

/// The looks that C++ has are all drawn.
fn atlas(sheet: &Sheet) -> SpriteAtlas {
    let recipe = sheet.recipe();
    let Picture::File(stem) = recipe.picture else {
        panic!("{} is not drawn", sheet.name());
    };
    let base = load_sprite(&stem, SpriteAtlas::from_xp).expect(&stem);
    match recipe.swoosh {
        Some(over) => {
            assert!(over.is_drawn);
            let cut = |xp: &_| SpriteAtlas::swoosh(xp, true);
            let swoosh = load_sprite(&over.sheet, cut).expect(&over.sheet);
            SpriteAtlas::with_swoosh(&base, over.animation, &swoosh)
        }
        None => base,
    }
}

/// Layout, anchors and hash of the visible cells, as the recorder writes them.
fn describe(atlas: &SpriteAtlas) -> Vec<String> {
    let join = |values: Vec<String>| values.join(",");
    let cells = atlas.frames.iter().flatten().flat_map(|cell| {
        if is_invisible(cell) {
            [0; 4]
        } else {
            [cell.fg, cell.bk, cell.gl, cell.spare]
        }
    });
    let [width, height] = atlas.frame_size;
    let mut fields = vec![
        (1 + u8::from(atlas.has_reflection)).to_string(),
        atlas.angles.to_string(),
        join(atlas.anims.iter().map(usize::to_string).collect()),
        format!("{width}x{height}"),
    ];
    let anchors = &atlas.anchors[..1 + usize::from(atlas.has_reflection)];
    fields.extend(
        [anchors[0], anchors[anchors.len() - 1]].map(|a| join(a.map(|v| v.to_string()).to_vec())),
    );
    fields.push(format!("{:08x}", fnv1a(FNV_START, cells)));
    fields
}

/// Skin, kind, mount, rig, head, chest, weapon, shield.
type Key = [u16; 8];

fn look([skin, kind, mount, rig, head, chest, weapon, shield]: Key) -> Option<Look<'static>> {
    let entry = |(slot, item): (u16, u16)| Entry {
        slot,
        item,
        style: catalog::STYLE_DEFAULT,
        flags: ENTRY_EQUIPPED,
        instance: 0,
    };
    let gear = [
        (slot::HEAD, head),
        (slot::ARMOR, chest),
        (slot::WEAPON, weapon),
        (slot::SHIELD, shield),
    ];
    let appearance = Appearance {
        skin,
        mount,
        rig,
        entries: gear
            .into_iter()
            .filter(|(_, item)| *item != 0)
            .map(entry)
            .collect(),
        ..default()
    };
    Skins::built_in().look(&appearance, kind)
}

/// The sheet with which Wallace stands and walks.
const WALLACE: &str = "2026-08-12-030327-wallace";

/// In C++ this shows the same sheet, so he stands on after his death. The port has one for it.
const DEATH_OF_WALLACE: Key = [102, kind::DEATH, 0, 0, 0, 0, 0, 0];

#[test]
fn every_look_matches_the_runtime() {
    let table = read_table(&format!("{DIR}/table.txt"));
    let mut keys = BTreeSet::new();
    for row in &table {
        let parts: Vec<_> = row.split(|field| field == "|").collect();
        if row[0] == "marker" {
            assert_eq!(describe(&SpriteAtlas::marker()), parts[1]);
            continue;
        }
        let key: Key = std::array::from_fn(|i| number(&parts[0][i]));
        keys.insert(key);
        let look = look(key).unwrap_or_else(|| panic!("{key:?} has no look"));
        let atlas = atlas(&look.sheet);
        if key == DEATH_OF_WALLACE {
            assert_eq!(look.sheet.name(), "skins/wallace/death");
            assert_eq!(atlas.anims, [5]);
            continue;
        }
        assert_eq!(describe(&atlas), parts[1], "{key:?}");
        let motions = [
            Locomotion::None,
            Locomotion::Idle,
            Locomotion::Moving,
            Locomotion::Airborne,
        ];
        assert_eq!(
            motions.map(|motion| look.animation(motion).to_string()),
            parts[2],
            "{key:?}"
        );
        let length = atlas.anims[0] as u32;
        let frames: Vec<_> = (0..=20)
            .map(|tick| look.playback.frame(tick, length).to_string())
            .collect();
        assert_eq!(frames, parts[3], "{key:?}");
    }
    assert_eq!(keys.len(), 208);

    // Everything else is unknown to the runtime. The port adds gear and mounts for skins that
    // have none there, creatures that every skin can ride, and nothing else.
    let items = [0, 402, 409, 410, 411, 417, 999];
    let mut known = 0;
    let mut added: BTreeMap<[u16; 3], usize> = BTreeMap::new();
    for skin in 100..=107 {
        for kind in [0, kind::IDLE_WALK, kind::ATTACK, kind::DEATH, 603] {
            for (mount, rig) in [
                (0, 0),
                (0, 1),
                (950, 0),
                (950, 1),
                (951, 0),
                (951, 1),
                (952, 1),
            ] {
                for gear in 0..items.len().pow(4) {
                    let [head, chest, weapon, shield] =
                        [0, 1, 2, 3].map(|i| items[gear / items.len().pow(i) % items.len()]);
                    let key = [skin, kind, mount, rig, head, chest, weapon, shield];
                    let is_known = look(key).is_some();
                    if keys.contains(&key) {
                        assert!(is_known, "{key:?}");
                        known += 1;
                    } else if is_known {
                        let is_equipped = gear != 0 || mount != 0;
                        let is_new = mount == 952 || !matches!(skin, 101 | 103);
                        assert!(is_equipped && is_new, "{key:?}");
                        *added.entry([skin, kind, mount]).or_default() += 1;
                    }
                }
            }
        }
    }
    assert_eq!(known, 208);
    println!("looks that C++ does not have, by skin, kind and mount: {added:#?}");
}

/// The look of the player whose death is on this sheet.
fn wearing(sheet: &str) -> Appearance {
    let mut appearance = Appearance::default();
    let skins = Skins::built_in();
    let mut names = ["wallace", "grandma", "dracula", "witch"].into_iter();
    let name = names.find(|skin| sheet.contains(skin));
    appearance.apply_profile(skins.requested(name.unwrap_or("adventurer")));
    if let Some(gear) = sheet.strip_prefix("plydie-") {
        let pieces = [
            (slot::ARMOR, item_id::ARMOUR),
            (slot::HEAD, item_id::HELMET),
            (slot::SHIELD, item_id::SHIELD),
            (slot::WEAPON, item_id::SWORD),
        ];
        for ((slot, item), digit) in pieces.into_iter().zip(gear.chars()) {
            assert!(('0'..='1').contains(&digit));
            if digit == '1' {
                appearance.wear(Entry {
                    slot,
                    item,
                    style: catalog::STYLE_DEFAULT,
                    flags: ENTRY_EQUIPPED,
                    instance: 0,
                });
            }
        }
    }
    let look = skins.look(&appearance, kind::DEATH).expect("look");
    let recorded = match look.sheet.name() {
        name if name == "skins/wallace/death" => WALLACE.to_string(),
        name => name,
    };
    assert_eq!(recorded, sheet);
    appearance
}

/// Put a thing into the scene the way the game does it.
fn add(world: &mut World, thing: &[String]) {
    let ground = |world: &World, x: &str, y: &str, above: &str| -> [f32; 3] {
        let [x, y, above] = [x, y, above].map(number::<f32>);
        let terrain = world.resource::<RuntimeTerrain>();
        let height = terrain
            .interpolate_height(x.into(), y.into())
            .expect("terrain");
        [x, y, height as f32 * 16.0 + above]
    };
    let kind = thing[0].as_str();
    if kind == "bolt" {
        let from = ground(world, &thing[1], &thing[2], &thing[3]);
        let to = ground(world, &thing[4], &thing[5], &thing[6]);
        let now = world.resource::<Time>().elapsed().as_micros() as u64;
        let shot = now - number::<u64>(&thing[7]);
        let mut shots = world.resource_mut::<Shots>();
        shots.swing(item_id::CROSSBOW, from, to, shot);
        shots.swing(item_id::SWORD, from, to, shot);
        return;
    }
    if kind == "block" {
        let block = WorldItem {
            id: 1,
            definition: match thing[5].as_str() {
                "16" => item_id::BLOCK,
                "40" => item_id::TALL_BLOCK,
                height => panic!("no block is {height} high"),
            },
            style: catalog::STYLE_DEFAULT,
            pos: ground(world, &thing[1], &thing[2], &thing[3]),
            is_placed: true,
            turn: 0,
        };
        world.resource_mut::<WorldItems>().0.push(block);
        return;
    }
    let sheet = &thing[1];
    let mut pos = ground(world, &thing[2], &thing[3], &thing[4]);
    let yaw = number(&thing[5]);
    if kind == "dead" {
        let ticks = number(&thing[6]);
        pos[2] = timeline::body_z(pos[2], ticks);
        world.spawn(Actor {
            appearance: wearing(sheet),
            presentation: Presentation {
                kind: kind::DEATH,
                started_tick: NOW - ticks,
                locomotion: Locomotion::None,
            },
            life: Life::Dead,
            is_player: true,
            pos,
            yaw,
            hp: 0,
            max_hp: 100,
            sample: Sample { pos, tick: NOW },
        });
        return;
    }
    let health = match kind {
        "npc" => Some([&thing[8], &thing[9]].map(|v| number(v))).filter(|[_, max]| *max > 0),
        // The runtime never fills the bars of players.
        "player" => Some([0, 1]),
        "item" => None,
        kind => panic!("{kind}"),
    };
    world.resource_mut::<SpriteQueue>().push(SpriteRenderEntry {
        sprite_name: sheet.clone(),
        pos,
        yaw,
        anim: number(&thing[6]),
        frame: number(&thing[7]),
        is_character: kind != "item",
        // The recorder makes its player the local one.
        local_body: kind == "player",
        npc: kind == "npc",
        dissolve: 0,
        health,
        creature: None,
    });
}

#[test]
fn scenes_match_the_runtime() {
    let mut world = scene::load();
    if scene::lacks_meshes(&world) {
        return;
    }
    scene::remove_items(&mut world);
    // The game asks for its own sprites by stem.
    let mut sprites = world.resource_mut::<SpriteRegistry>();
    let by_stem: HashMap<_, _> = sprites
        .loaded
        .iter()
        .map(|(name, atlas)| (name.trim_end_matches(".xp").to_string(), atlas.clone()))
        .collect();
    sprites.loaded.extend(by_stem);
    // So that the light around him can still be compared.
    let standing = sprites.loaded[WALLACE].clone();
    sprites
        .loaded
        .insert("skins/wallace/death".into(), standing);
    world.init_resource::<ActorSkins>();
    world.init_resource::<Effects>();
    world.init_resource::<PlacedMeshes>();
    world.init_resource::<WorldItems>();
    world.init_resource::<HeldPreview>();
    world.init_resource::<Shots>();
    world.insert_resource(GameTick(NOW));
    world.resource_mut::<ShapeVectorConfig>().mode = ShapeVectorMode::OriginalOnly;
    let mut schedule = Schedule::default();
    schedule.add_systems((show_actors, show_items, show_shots, render_pipeline_system).chain());

    let mut table = read_table(&format!("{DIR}/scenes.txt"))
        .into_iter()
        .peekable();
    let mut count = 0;
    let mut failures = Vec::new();
    while let Some(row) = table.next() {
        assert_eq!(row[0], "scene");
        world.insert_resource(GameCamera::default());
        let place = [number(&row[2]), number(&row[3])];
        scene::set_view(&mut world, place, number(&row[4]), row[5] == "1", 0);
        while let Some(thing) = table.next_if(|row| row[0] != "scene") {
            add(&mut world, &thing);
        }
        schedule.run(&mut world);
        failures.extend(check_frame(DIR, &row[1], world.resource::<AsciiCellGrid>()));
        count += 1;

        world.resource_mut::<WorldItems>().0.clear();
        world.insert_resource(Shots::default());
        let actors: Vec<_> = world
            .query_filtered::<Entity, With<Actor>>()
            .iter(&world)
            .collect();
        for actor in actors {
            world.despawn(actor);
        }
    }
    assert_eq!(count, 21);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn blood_lands_on_the_same_cells() {
    let mut world = scene::load();
    let mut terrain = world.resource_mut::<RuntimeTerrain>();
    let mut places = Vec::new();
    terrain.for_each_patch(|patch| places.push((patch.y, patch.x)));
    places.sort_unstable();
    for row in read_table(&format!("{DIR}/decals.txt")) {
        let [x, y, radius] = [0, 1, 2].map(|i| number(&row[i]));
        let material = number(&row[3]);
        terrain.paint([x, y], radius, material);
        let words = places.iter().flat_map(|&(y, x)| {
            let patch = terrain.get_patch_at(x, y).expect("patch");
            patch
                .visual
                .as_flattened()
                .iter()
                .flat_map(|word| word.to_le_bytes())
        });
        assert_eq!(
            format!("{:08x}", fnv1a(FNV_START, words)),
            row[5],
            "{row:?}"
        );
    }
    // The renderer draws the patches of the tree, not those of the map.
    terrain.for_each_patch(|patch| {
        assert_eq!(
            patch.visual,
            terrain.get_patch_at(patch.x, patch.y).unwrap().visual
        );
    });
}
