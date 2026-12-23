//! Putting one map into another.

use asciicker_sim::a3d::{Instance, VISUAL_CELLS};

use crate::document::Document;
use crate::view::View;
use crate::world::{USE_TREE, VISIBLE, moved};

/// What a merge has added.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Merged {
    pub patches: usize,
    pub instances: usize,
}

/// By how many patches a map is moved to be where one looks at.
pub fn offset(view: &View) -> [i32; 2] {
    [0, 1].map(|i| (f64::from(view.pos[i]) / VISUAL_CELLS as f64 + 0.5).floor() as i32)
}

impl Document {
    /// Add all that is on another map, moved by some patches. Where both have terrain the
    /// higher one stays, with the materials of this map.
    pub fn merge(&mut self, other: &Document, [dx, dy]: [i32; 2]) -> Merged {
        let by = [dx, dy].map(|v| f64::from(v * VISUAL_CELLS as i32));
        let by = [by[0], by[1], 0.0];
        let mut merged = Merged::default();
        self.grouped(|document| {
            for from in other.terrain.ids() {
                let from = other.terrain.patch(from);
                let (x, y) = (from.x + dx, from.y + dy);
                let is_new = document.terrain.get(x, y).is_none();
                let id = document.add_patch(x, y, 0);
                if is_new {
                    document.edit_visuals(id, |visuals| *visuals = from.visual);
                }
                document.edit_heights(id, |heights| {
                    let from = from.height.as_flattened();
                    for (height, &from) in heights.as_flattened_mut().iter_mut().zip(from) {
                        *height = (*height).max(from);
                    }
                });
                if is_new {
                    document.set_diagonals(id, from.diag);
                }
                merged.patches += 1;
            }
            for id in other.world.listed_order() {
                let mut data = moved(other.world.get(id).clone(), by);
                match &mut data {
                    Instance::Mesh {
                        flags,
                        story_id,
                        inst_name,
                        ..
                    } => {
                        *flags = USE_TREE | VISIBLE;
                        *story_id = -1;
                        inst_name.clear();
                    }
                    Instance::Sprite { story_id, .. } | Instance::Item { story_id, .. } => {
                        *story_id = -1;
                    }
                }
                document.add_instance(data);
                merged.instances += 1;
            }
            document.rebuild_world();
            if !other.generators.is_empty() {
                document.edit_generators(|generators| {
                    generators.extend(other.generators.iter().map(|generator| {
                        let mut generator = *generator;
                        generator.pos[0] += by[0] as f32;
                        generator.pos[1] += by[1] as f32;
                        generator
                    }));
                });
            }
            if !other.markers.is_empty() {
                document.edit_markers(|markers| {
                    markers.extend(other.markers.iter().map(|marker| {
                        let mut marker = marker.clone();
                        marker.pos[0] += by[0] as f32;
                        marker.pos[1] += by[1] as f32;
                        marker
                    }));
                });
            }
        });
        merged
    }
}
