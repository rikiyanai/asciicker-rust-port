#[path = "common/pictures.rs"]
#[allow(dead_code)]
mod pictures_of;
#[path = "common/scene.rs"]
#[allow(dead_code)]
mod scene;

use asciicker_engine::asset_loader::constants::HEIGHT_SCALE;
use asciicker_engine::output::ascii_cell_grid::AsciiCellGrid;
use asciicker_engine::render::config::RenderConfig;
use asciicker_engine::render::pipeline::{PlacedMeshes, render_pipeline_system};
use asciicker_engine::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use asciicker_engine::terrain::RuntimeTerrain;
use bevy::prelude::*;
use pictures_of::level_place;

const SIZE: [u32; 2] = [90, 52];

#[test]
fn npc_crossings_preserve_visible_local_cells() {
    let mut world = scene::load();
    scene::remove_items(&mut world);
    world.insert_resource(RenderConfig {
        ascii_width: SIZE[0],
        ascii_height: SIZE[1],
    });
    world.insert_resource(AsciiCellGrid::new(SIZE[0], SIZE[1]));
    world.init_resource::<PlacedMeshes>();
    let place = level_place(world.resource::<RuntimeTerrain>());
    let z = world
        .resource::<RuntimeTerrain>()
        .interpolate_height(place[0].into(), place[1].into())
        .unwrap() as f32
        * HEIGHT_SCALE as f32;
    let mut schedule = Schedule::default();
    schedule.add_systems(render_pipeline_system);
    let mut render = |player: bool, npc: Option<[f32; 2]>, protect: bool, reverse: bool| {
        scene::set_view(&mut world, place, 0.0, false, 0);
        for local in [reverse, !reverse] {
            if local && !player || !local && npc.is_none() {
                continue;
            }
            let [x, y] = if local { [0., 0.] } else { npc.unwrap() };
            world.resource_mut::<SpriteQueue>().push(SpriteRenderEntry {
                sprite_name: if local {
                    "player-0001.xp"
                } else {
                    "2026-08-12-030327-gromit.xp"
                }
                .to_owned(),
                pos: [place[0] + x, place[1] + y, z],
                is_character: true,
                local_body: local && protect,
                npc: !local,
                ..default()
            });
        }
        schedule.run(&mut world);
        let g = world.resource::<AsciiCellGrid>();
        (0..g.char_indices.len())
            .map(|i| (g.char_indices[i], g.fg_colors[i], g.bg_colors[i]))
            .collect::<Vec<_>>()
    };
    let background = render(false, None, false, false);
    let alone = render(true, None, true, false);
    assert!(
        alone
            .iter()
            .zip(&background)
            .filter(|(a, b)| a != b)
            .count()
            > 10
    );
    // Compare each composite with the isolated player. The negative control
    // must lose cells or we have not exercised an actual overlap.
    let mut prior = 0;
    let mut after = 0;
    for y in [-3., 0., 3.] {
        for x in -4..=4 {
            for rev in [false, true] {
                for on in [false, true] {
                    let g = render(true, Some([x as f32, y]), on, rev);
                    let lost = (0..g.len())
                        .filter(|&i| alone[i] != background[i] && g[i] != alone[i])
                        .count();
                    if on {
                        after += lost;
                    } else {
                        prior += lost;
                    }
                }
            }
        }
    }
    println!("54 crossings, changed body cells with priority off {prior}, on {after}");
    assert!(prior > 0);
    assert_eq!(after, 0);
}
