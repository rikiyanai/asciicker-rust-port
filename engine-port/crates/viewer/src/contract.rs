//! What is known about the layers of the sheets: hand notes, proposals and the reviewed role
//! of each cell. Read from the packed file, or from the JSON files by [`crate::ledger`].

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Result, fail};

/// The status of the layers that only the engine reads.
const ENGINE_METADATA: &str = "not_applicable_engine_metadata";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contract {
    /// Who stands behind the cell roles.
    pub authority: String,
    pub totals: Totals,
    /// Ordered by sheet and layer number.
    pub layers: Vec<Layer>,
    pub units: Vec<Unit>,
    pub custom: Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub sheets: u64,
    pub layers: u64,
    pub visual_layers: u64,
    pub metadata_layers: u64,
    pub raw_cells: u64,
    pub visible_cells: u64,
}

/// One layer of a sheet with the evidence for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub key: String,
    /// File name of the sheet without extension.
    pub sheet: String,
    pub source_path: String,
    pub source_sha256: String,
    pub index: usize,
    pub frame_size: (usize, usize),
    /// Position in [`Contract::units`]; none for sheets outside the reviewed corpus.
    pub unit: Option<usize>,
    pub hand_status: Option<String>,
    pub hand_label: Option<String>,
    pub hand_note: Option<String>,
    pub machine_guess: Option<String>,
    pub machine_guess_source: Option<String>,
    pub proposed_roles: Vec<String>,
    pub topology_class: Option<String>,
    pub queue_class: Option<String>,
    pub blockers: Vec<String>,
    pub exact_matches: Vec<String>,
    pub near_matches: Vec<String>,
    pub contradictions: Vec<String>,
    pub topology_note: String,
}

impl Layer {
    /// The key without the layer number.
    pub fn key_stem(&self) -> &str {
        key_stem(&self.key)
    }
}

pub fn key_stem(key: &str) -> &str {
    key.rsplit_once("-L").map_or(key, |(stem, _)| stem)
}

/// Layers with equal cells, reviewed once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub state: String,
    pub layer_sha256: String,
    /// Whether a decision about the cell roles is recorded.
    pub decided: bool,
    pub grid: RoleGrid,
}

/// The operation and the roles of every cell of a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleGrid {
    pub angles: usize,
    /// Columns of the sheet: all frames, then their reflections.
    pub frames: usize,
    pub width: usize,
    pub height: usize,
    pub kinds: Vec<CellKind>,
    /// A character per cell, `0` for the first kind; by angle, frame, row, column.
    cells: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellKind {
    pub operation: String,
    pub visible: bool,
    /// Empty for a transparent cell and for one without a decision.
    pub roles: Vec<String>,
}

/// Position of a cell: angle, frame, row, column.
pub type Place = [usize; 4];

impl RoleGrid {
    /// Builds the grid by asking for the kind of every cell.
    pub fn build(
        [angles, frames, width, height]: [usize; 4],
        mut kind_at: impl FnMut(Place) -> Result<CellKind>,
    ) -> Result<Self> {
        let mut grid = Self {
            angles,
            frames,
            width,
            height,
            kinds: Vec::new(),
            cells: String::new(),
        };
        for place in grid.places() {
            let kind = kind_at(place)?;
            let index = grid
                .kinds
                .iter()
                .position(|known| *known == kind)
                .unwrap_or_else(|| {
                    grid.kinds.push(kind);
                    grid.kinds.len() - 1
                });
            if index > usize::from(b'~' - b'0') {
                fail!("a layer has more kinds of cells than the data file can hold");
            }
            grid.cells.push(char::from(b'0' + index as u8));
        }
        Ok(grid)
    }

    pub fn len(&self) -> usize {
        self.angles * self.frames * self.width * self.height
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn places(&self) -> impl Iterator<Item = Place> + use<> {
        let (frames, width, height) = (self.frames, self.width, self.height);
        (0..self.len()).map(move |index| {
            let row = index / width;
            [
                row / height / frames,
                row / height % frames,
                row % height,
                index % width,
            ]
        })
    }

    /// The number of a cell in the order of [`Self::places`].
    pub fn index(&self, [angle, frame, y, x]: Place) -> Option<usize> {
        let inside =
            angle < self.angles && frame < self.frames && y < self.height && x < self.width;
        inside.then(|| ((angle * self.frames + frame) * self.height + y) * self.width + x)
    }

    pub fn kind(&self, place: Place) -> Option<&CellKind> {
        let cell = self.cells.as_bytes().get(self.index(place)?)?;
        self.kinds.get(usize::from(cell.wrapping_sub(b'0')))
    }

    /// All roles in the layer, in alphabetical order.
    pub fn roles(&self) -> Vec<String> {
        let roles: BTreeSet<_> = self
            .kinds
            .iter()
            .flat_map(|kind| &kind.roles)
            .cloned()
            .collect();
        roles.into_iter().collect()
    }
}

/// The sheets made for this project, with the contract they came with. They are not part of
/// the reviewed corpus: nobody reviewed their cells one by one.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Custom {
    pub authority: bool,
    pub owner: String,
    pub sheets: Vec<CustomSheet>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomSheet {
    #[serde(flatten)]
    pub contract: CustomEntry,
    pub layers: usize,
    pub frame_size: (usize, usize),
}

/// An entry of `custom_source_contract.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomEntry {
    pub source_xp: String,
    pub source_xp_id: String,
    pub source_sha256: String,
    pub source_commit: String,
    pub source_kind: String,
    pub visual_layer_index: usize,
    pub render_operations: Vec<String>,
    pub semantic_contributions: Vec<String>,
    pub review_unit_id: String,
}

impl Contract {
    pub fn read(path: &Path) -> Result<Self> {
        crate::read_packed(path)
    }

    pub fn layer(&self, key: &str) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.key == key)
    }

    /// The sheet named `value`, or the only one whose layers have such keys.
    pub fn resolve_sheet(&self, value: &str) -> String {
        if self.layers.iter().any(|layer| layer.sheet == value) {
            return value.to_owned();
        }
        let matches: BTreeSet<&str> = self
            .layers
            .iter()
            .filter(|layer| layer.key_stem() == value)
            .map(|layer| layer.sheet.as_str())
            .collect();
        match matches.first() {
            Some(sheet) if matches.len() == 1 => (*sheet).to_owned(),
            _ => value.to_owned(),
        }
    }

    pub fn unit(&self, layer: &Layer) -> Option<&Unit> {
        self.units.get(layer.unit?)
    }

    /// The layers of a sheet that tell the engine about it and are not drawn; none without a
    /// contract for the sheet.
    pub fn metadata_layers(&self, sheet: &str) -> Vec<usize> {
        let layers = self.layers.iter().filter(|layer| {
            layer.sheet == sheet && layer.hand_status.as_deref() == Some(ENGINE_METADATA)
        });
        let custom = self.custom.sheets.iter();
        let custom = custom.filter(|custom| custom.contract.source_xp_id == sheet);
        layers
            .map(|layer| layer.index)
            .chain(custom.flat_map(|custom| 0..custom.contract.visual_layer_index))
            .collect()
    }

    /// The roles somebody confirmed for the cells of the layer.
    pub fn reviewed_roles(&self, layer: &Layer) -> Vec<String> {
        self.unit(layer)
            .map_or_else(Vec::new, |unit| unit.grid.roles())
    }
}
