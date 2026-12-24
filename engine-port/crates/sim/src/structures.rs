//! What players can build with, as `structures.json` describes it. The file is part of the program,
//! so that servers and clients of one version always agree. See `docs/STRUCTURES.md`.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::catalog::{Block, Item, ItemUse, slot};

/// The lowest and the highest corner of a part of a block, which reaches from -1 to 1 across and
/// from 0 to 1 up.
pub type Part = [[f32; 3]; 2];

/// The only part of blocks that fill all of their space.
pub const CUBE: &[Part] = &[[[-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]]];

/// Players reach this many times the height of a block above their feet to put it on others.
const MAX_LAYERS: f32 = 4.0;

/// In the order of the file.
pub static STRUCTURES: LazyLock<Vec<Structure>> = LazyLock::new(|| {
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("../structures.json")).expect("structures.json");
    entries.into_iter().map(Entry::structure).collect()
});

#[derive(Debug)]
pub struct Structure {
    pub item: Item,
    /// How to draw the sheet and the mesh. `None` if those of C++ are used.
    pub drawing: Option<Drawing>,
    /// A sheet that is drawn for approval. The game does not use it.
    pub proposed_sheet: Option<String>,
    /// Nobody has approved it yet.
    pub is_candidate: bool,
}

impl Structure {
    pub fn block(&self) -> &Block {
        self.item.block.as_ref().expect("structures are blocks")
    }
}

/// What the pictures show besides the boxes.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Drawing {
    pub material: Material,
    /// Sides that the mesh shows darker, for shapes that are hard to see otherwise.
    pub dark_sides: Vec<Side>,
    /// How bright these sides are compared with the others. Half as bright if it is not said.
    pub dark_shade: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    #[default]
    Stone,
    Wood,
}

/// A side of a structure that is not turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    East,
    West,
    North,
    South,
}

/// One entry of the file. Lengths are world units and heights are raw.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: u16,
    slug: String,
    /// The slug of the structure whose sheet and mesh it shares.
    looks_like: Option<String>,
    /// A sheet of its own instead of the one that belongs to the slug.
    sheet: Option<String>,
    proposed_sheet: Option<String>,
    half_width: f64,
    height: f64,
    boxes: Vec<[[f64; 3]; 2]>,
    #[serde(default)]
    is_directed: bool,
    #[serde(default)]
    is_deck: bool,
    reach: Option<f32>,
    durability: Option<u16>,
    drawing: Option<Drawing>,
    #[serde(default)]
    is_candidate: bool,
}

impl Entry {
    fn structure(self) -> Structure {
        let scale = [self.half_width, self.half_width, self.height];
        let parts: Vec<Part> = self
            .boxes
            .iter()
            .map(|corners| corners.map(|corner| [0, 1, 2].map(|i| (corner[i] / scale[i]) as f32)))
            .collect();
        let look = self.looks_like.as_ref().unwrap_or(&self.slug);
        let sheet = format!("{}-angles", look.replace('_', "-"));
        // These live as long as the program.
        let keep = |text: String| -> &'static str { text.leak() };
        let height = self.height as f32;
        let block = Block {
            durability: self.durability.unwrap_or(3),
            place_distance: 4.0,
            half_width: self.half_width as f32,
            height,
            parts: if parts == CUBE { CUBE } else { parts.leak() },
            is_directed: self.is_directed,
            is_deck: self.is_deck,
            reach: self.reach.unwrap_or(height * MAX_LAYERS),
            mesh: keep(format!("{look}_mesh")),
        };
        Structure {
            item: Item {
                id: self.id,
                slot: slot::HELD,
                mount: 0,
                usage: ItemUse::Block,
                sprite: keep(self.sheet.unwrap_or(sheet)),
                slug: keep(self.slug),
                swing_kind: 0,
                swing_ticks: 0,
                swing_range: 0.0,
                projectile_units_per_tick: 0.0,
                break_power: 1,
                block: Some(block),
            },
            drawing: self.drawing,
            proposed_sheet: self.proposed_sheet,
            is_candidate: self.is_candidate,
        }
    }
}

/// The structure with this slug.
pub fn structure(slug: &str) -> Option<&'static Structure> {
    STRUCTURES.iter().find(|s| s.item.slug == slug)
}

/// The id of a structure that has to be there.
#[cfg(test)]
pub(crate) fn id(slug: &str) -> u16 {
    structure(slug).expect(slug).item.id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn every_structure_is_sound() {
        let ids: Vec<u16> = catalog::ITEMS.iter().map(|item| item.id).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}");
        for structure in STRUCTURES.iter() {
            let slug = structure.item.slug;
            let parts = structure.block().parts;
            let is_inside = |[low, high]: &Part| {
                (0..3).all(|i| {
                    let lowest = if i == 2 { 0.0 } else { -1.0 };
                    lowest <= low[i] && low[i] < high[i] && high[i] <= 1.0
                })
            };
            assert!(parts.iter().all(is_inside), "{slug} is larger than it says");
            assert!(parts.iter().any(|part| part[0][2] == 0.0), "{slug} floats");
            assert!(parts.iter().any(|part| part[1][2] == 1.0), "{slug} is low");
            for (i, a) in parts.iter().enumerate() {
                let overlaps = |b: &Part| (0..3).all(|i| a[0][i] < b[1][i] && b[0][i] < a[1][i]);
                assert!(!parts[i + 1..].iter().any(overlaps), "{slug} overlaps");
            }
            // Quarter turns have to show up on the wire if they make a difference.
            let turned =
                |[low, high]: &Part| [[-high[1], low[0], low[2]], [-low[1], high[0], high[2]]];
            let is_same_turned = parts.iter().all(|part| parts.contains(&turned(part)));
            assert_eq!(structure.block().is_directed, !is_same_turned, "{slug}");
        }
    }

    #[test]
    fn structures_of_cpp_come_first_and_are_approved() {
        let originals = ["legacy_yy_block", "tall_yy_block"];
        for (structure, slug) in STRUCTURES.iter().zip(originals) {
            assert_eq!(structure.item.slug, slug);
            assert!(structure.drawing.is_none() && !structure.is_candidate);
        }
        assert!(STRUCTURES[2..].iter().all(|s| s.drawing.is_some()));
    }
}
