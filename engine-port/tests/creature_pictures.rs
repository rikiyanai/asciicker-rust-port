//! Writes pictures of the creatures with and without riders, as the game draws them, for people to
//! judge. They are not compared with anything.
//!
//! `CREATURE_PICTURES=folder cargo test --test creature_pictures -- --ignored`

#[path = "common/pictures.rs"]
mod pictures;
#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use asciicker_engine::actors::compose::{Canvas, Piece};
use asciicker_engine::actors::sheets::ActorSkins;
use asciicker_engine::actors::{Actor, GameTick, move_creatures, show_actors};
use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::effects::Effects;
use asciicker_engine::render::pipeline::render_pipeline_system;
use asciicker_engine::render::sprite_atlas::SpriteRegistry;
use asciicker_engine::terrain::RuntimeTerrain;
use asciicker_sim::appearance::{Appearance, Entry, Locomotion, Presentation};
use asciicker_sim::catalog::{self, item_id, kind};
use asciicker_sim::creatures::{CREATURES, Creature};
use asciicker_sim::movement::HEIGHT_SCALE;
use asciicker_sim::skins::Skins;
use bevy::prelude::*;
use pictures::{level_place, save};

const SIZE: [u32; 2] = [100, 56];

/// Somebody who comes to `end`, counted from the middle of the picture.
struct Walker {
    look: Appearance,
    is_player: bool,
    end: [f32; 2],
    facing: f32,
}

/// The `i`th of some, of which every second one is wild if it can be.
fn animal(creature: &Creature, i: usize, end: [f32; 2], facing: f32) -> Walker {
    let tame = (creature.profile, creature.skin);
    let wild = creature.wild.as_ref().filter(|_| i % 2 == 1);
    let (profile, skin) = wild.map_or(tame, |wild| (wild.profile, wild.skin));
    let look = Appearance {
        profile,
        skin,
        ..default()
    };
    Walker {
        look,
        is_player: false,
        end,
        facing,
    }
}

fn person(alias: &str, items: &[u16], mount: u16, end: [f32; 2], facing: f32) -> Walker {
    let mut look = Appearance::default();
    look.apply_profile(Skins::built_in().requested(alias));
    for &id in items {
        look.wear(Entry::worn(catalog::item(id).expect("an item")));
    }
    look.set_mount(mount);
    Walker {
        look,
        is_player: true,
        end,
        facing,
    }
}

/// Puts the sheet of a look together, if it needs that.
fn load_look(world: &mut World, look: &Appearance) {
    let Some(look) = Skins::built_in().look(look, kind::IDLE_WALK) else {
        return;
    };
    let read = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/sprites/{name}.xp"));
        parse_xp(&std::fs::read(path).expect(name)).expect("a sheet")
    };
    let layers = look.sheet.layers();
    let pieces = layers.parts.iter().map(|part| {
        let piece = Piece::read(&read(part.sheet), part.role).expect("a piece");
        (part.sheet.to_string(), piece)
    });
    let pieces: HashMap<_, _> = pieces.collect();
    let sheet = Canvas::compose(&layers, &pieces).expect("a whole sheet");
    let sprites = &mut world.resource_mut::<SpriteRegistry>().loaded;
    sprites.insert(look.sheet.name(), sheet.atlas());
}

fn scenes() -> Vec<(String, f32, Vec<Walker>)> {
    use item_id::{ARMOUR, HELMET, SHIELD, SWORD};
    let mut scenes = Vec::new();
    for creature in CREATURES.iter() {
        let (name, mount) = (creature.name, creature.item.mount);
        for yaw in [20.0, 200.0] {
            let quarter = |i: usize| (i as f32) * 90.0;
            let places = [[-19.0, 8.0], [-19.0, -12.0], [19.0, -12.0], [19.0, 8.0]];
            let mut alone: Vec<_> = (0..4)
                .map(|i| animal(creature, i, places[i], quarter(i)))
                .collect();
            alone.push(person("", &[], 0, [0.0; 2], 0.0));
            scenes.push((format!("{name}-{yaw}"), yaw, alone));
            let riders = ["", "witch", "wallace", "dracula"].into_iter().enumerate();
            let gear: &[u16] = &[HELMET, ARMOUR, SHIELD, SWORD];
            let riders = riders.map(|(i, alias)| {
                let gear = if i % 2 == 0 { gear } else { &[] };
                person(alias, gear, mount, places[i], quarter(i))
            });
            scenes.push((format!("{name}-ridden-{yaw}"), yaw, riders.collect()));
        }
    }
    scenes
}

#[test]
#[ignore = "writes pictures to the folder CREATURE_PICTURES"]
fn write_pictures() {
    let folder = PathBuf::from(std::env::var_os("CREATURE_PICTURES").expect("a folder"));
    let mut world = scene::load();
    scene::remove_items(&mut world);
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world.init_resource::<ActorSkins>();
    world.init_resource::<GameTick>();
    world.init_resource::<Effects>();
    let place = level_place(world.resource::<RuntimeTerrain>());
    let walk = world.register_system(move_creatures);
    let show = world.register_system(show_actors);
    let draw = world.register_system(render_pipeline_system);
    for (name, yaw, walkers) in scenes() {
        scene::set_view(&mut world, place, yaw, false, 0);
        let entities: Vec<Entity> = walkers.iter().map(|_| world.spawn_empty().id()).collect();
        for walker in &walkers {
            load_look(&mut world, &walker.look);
        }
        for frame in 0..=40 {
            for (walker, &entity) in walkers.iter().zip(&entities) {
                let way = (frame - 40) as f32 * 0.5;
                let (sin, cos) = walker.facing.to_radians().sin_cos();
                let x = place[0] + walker.end[0] + sin * way;
                let y = place[1] + walker.end[1] - cos * way;
                let terrain = world.resource::<RuntimeTerrain>();
                let ground = terrain
                    .interpolate_height(x.into(), y.into())
                    .expect("land");
                let actor = Actor {
                    appearance: walker.look.clone(),
                    presentation: Presentation {
                        kind: kind::IDLE_WALK,
                        started_tick: 1,
                        locomotion: Locomotion::Moving,
                    },
                    is_player: walker.is_player,
                    pos: [x, y, ground as f32 * HEIGHT_SCALE],
                    yaw: walker.facing,
                    ..default()
                };
                world.entity_mut(entity).insert(actor);
            }
            world.resource_mut::<GameTick>().0 = frame as u32 / 2;
            let mut time = world.get_resource_or_init::<Time>();
            time.advance_by(Duration::from_micros(16_667));
            world.run_system(walk).expect("the creatures walk");
        }
        world.run_system(show).expect("the actors are shown");
        world.run_system(draw).expect("the picture is drawn");
        save(
            &folder.join(format!("{name}.png")),
            world.resource::<AsciiCellGrid>(),
        );
        for entity in entities {
            world.despawn(entity);
        }
    }
}
