//! Merges maps with everything on them, of which the C++ editor takes over only a part.

use asciicker_editor::assets::Library;
use asciicker_editor::document::Document;
use asciicker_editor::world::position;
use asciicker_sim::a3d::{DEFAULT_MATERIAL_KEY, Instance, MinimapMarker};
use asciicker_sim::map_data::EnemyGenerator;

fn document() -> Document {
    Document::new(Library::default())
}

#[test]
fn everything_is_merged_and_can_be_undone() {
    let mut other = document();
    let id = other.add_patch(0, 0, 500);
    other.edit_visuals(id, |visuals| visuals[0][0] = 7);
    other.add_patch(1, 0, 500);
    let pos = [4.0, 5.0, 500.0];
    other.add_instance(Instance::Mesh {
        mesh_id: "nowhere.akm".into(),
        inst_name: "name".into(),
        tm: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 4.0, 5.0, 500.0, 1.0,
        ],
        flags: 3,
        story_id: 9,
        material_key: DEFAULT_MATERIAL_KEY,
        uid: 0,
    });
    other.add_instance(Instance::Sprite {
        sprite_name: "nothing.xp".into(),
        pos,
        yaw: 90.0,
        anim: 1,
        frame: 2,
        reps: [0; 4],
        flags: 3,
        story_id: 9,
    });
    other.edit_generators(|generators| {
        generators.push(EnemyGenerator {
            pos,
            ..EnemyGenerator::default()
        });
    });
    other.edit_markers(|markers| {
        markers.push(MinimapMarker {
            name: "place".into(),
            label: "A place".into(),
            pos: [4.0, 5.0],
            fg: 1,
            glyph: 2,
            kind: 0,
        });
    });

    let mut document = document();
    let lower = document.add_patch(2, 3, 100);
    let higher = document.add_patch(3, 3, 0);
    document.edit_heights(lower, |heights| *heights = [[100; 5]; 5]);
    document.edit_heights(higher, |heights| *heights = [[900; 5]; 5]);
    document.edit_visuals(lower, |visuals| visuals[0][0] = 1);
    document.history.clear();
    let before = document.to_map().write().unwrap();
    let merged = document.merge(&other, [2, 3]);
    assert_eq!((merged.patches, merged.instances), (2, 2));

    assert_eq!(document.terrain.len(), 2);
    assert_eq!(document.terrain.patch(lower).height, [[500; 5]; 5]);
    assert_eq!(document.terrain.patch(lower).visual[0][0], 1);
    assert_eq!(document.terrain.patch(higher).height, [[900; 5]; 5]);
    let there = [20.0, 29.0, 500.0];
    let ids = document.world.listed_order();
    assert_eq!(ids.len(), 2);
    for id in ids {
        assert_eq!(position(document.world.get(id)), there);
    }
    assert_eq!(document.generators[0].pos, [20.0, 29.0, 500.0]);
    assert_eq!(document.markers[0].pos, [20.0, 29.0]);

    document.undo(0);
    assert_eq!(document.to_map().write().unwrap(), before);
}

#[test]
fn a_new_map_is_made_of_an_image() {
    use image::{DynamicImage, GrayImage, Luma};
    // Room for four patches in each direction, of which those at the sides are left out.
    let image = GrayImage::from_fn(17, 17, |x, y| Luma([(x + 10 * y) as u8]));
    let mut document = document();
    document.add_image(&DynamicImage::ImageLuma8(image));
    assert_eq!(document.terrain.bounds(), Some([1, 1, 2, 2]));
    let patch = document.terrain.patch(document.terrain.get(2, 1).unwrap());
    assert_eq!(patch.height[0][0], 4 * (8 + 40));
    assert_eq!(patch.height[4][3], 4 * (11 + 80));
}
