//! The body regions of a sheet and the evidence cards of its family.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::text::python_text;
use crate::{Error, Result, fail, read_packed};

/// Everything the inspector needs besides the sheets.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct UvData {
    /// Name of the JSON file the regions came from.
    pub file_name: String,
    pub regions: RegionMap,
    /// Evidence cards of all families, only with the fields of [`CARD_FIELDS`].
    pub cards: Vec<Value>,
}

/// Which cell of a frame belongs to which body region, per angle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionMap {
    /// The sheet, relative to the folder of the JSON file.
    pub reference_xp: String,
    pub semantic_layer: usize,
    pub frame_width: usize,
    pub frame_height: usize,
    pub angles: usize,
    /// By angle number.
    pub frames: BTreeMap<usize, Vec<Region>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub name: String,
    pub confidence: String,
    pub source_layer: Option<usize>,
    /// Decides the place of the region in a body map.
    pub slot: String,
    /// Column and row.
    pub cells: Vec<(usize, usize)>,
}

/// The fields of an evidence card that the inspector shows or sorts by.
const CARD_FIELDS: [&str; 25] = [
    "family",
    "card_id",
    "raw_layer_index",
    "source_xp_resolution",
    "review.review_rank",
    "review.queue_class_name",
    "review.rationale",
    "hand.status",
    "hand.pre_source",
    "hand.corrected_label",
    "hand.note",
    "hand.pre_guess",
    "hand.auto_propagated_from",
    "hand.auto_propagation_kind",
    "engine.fixed_role",
    "engine.is_overlay",
    "engine.overlay_ordinal",
    "engine.swoosh_cyan_fg_detected",
    "engine.family_layer_count",
    "engine.frame_topology",
    "cells.glyph_count",
    "cells.visible_glyph_set",
    "glyph_similarity.exact_matches",
    "glyph_similarity.near_matches",
    "source_key",
];

impl UvData {
    pub fn read(path: &Path) -> Result<Self> {
        read_packed(path)
    }

    /// Reads a region map in JSON and the evidence cards beside it, if there are any.
    pub fn from_json(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)
            .map_err(|_| Error(format!("anchor file not found: {}", path.display())))?;
        let not_a_map = |error: String| {
            Error(format!(
                "not an anchor-schema semantic map: {}\n  {error}",
                path.display()
            ))
        };
        let value = serde_json::from_slice(&bytes).map_err(|error| not_a_map(error.to_string()))?;
        let regions = parse_regions(&value).map_err(|error| not_a_map(error.to_string()))?;
        let cards = std::fs::read_to_string(path.with_file_name("layer_evidence_cards.jsonl"));
        Ok(Self {
            file_name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            regions,
            cards: cards
                .unwrap_or_default()
                .lines()
                .filter_map(read_card)
                .collect(),
        })
    }

    /// The cards of one family, the ones to look at first in front.
    pub fn family_cards(&self, family: &str) -> Vec<Value> {
        let of_family = self.cards.iter().filter(|card| card["family"] == family);
        let mut cards: Vec<Value> = of_family.cloned().collect();
        cards.sort_by_key(|card| card["review"]["review_rank"].as_i64().unwrap_or(1_000_000));
        cards
    }
}

/// A card of the JSONL file without the fields nobody sees; lines that are no card are skipped.
fn read_card(line: &str) -> Option<Value> {
    let card: Value = serde_json::from_str(line).ok()?;
    let mut kept = Map::new();
    for path in CARD_FIELDS {
        let (group, field) = path
            .split_once('.')
            .map_or((None, path), |(a, b)| (Some(a), b));
        let source = group.map_or(Some(&card), |group| card.get(group))?;
        let Some(value) = source.get(field) else {
            continue;
        };
        // Of the matches only the number is shown.
        let value = match value.as_array() {
            Some(matches) if group == Some("glyph_similarity") => Value::from(matches.len()),
            _ => value.clone(),
        };
        let target = match group {
            None => &mut kept,
            Some(group) => kept
                .entry(group)
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()?,
        };
        target.insert(field.to_owned(), value);
    }
    Some(Value::Object(kept))
}

fn positive(value: Option<&Value>, name: &str) -> Result<usize> {
    match value.and_then(Value::as_u64) {
        Some(number) if number > 0 => Ok(number as usize),
        _ => fail!("{name} must be a positive integer"),
    }
}

fn parse_regions(data: &Value) -> Result<RegionMap> {
    for key in ["frame_w", "frame_h", "grid_layout", "frames"] {
        if data.get(key).is_none() {
            fail!("anchor JSON missing required top-level key: '{key}'");
        }
    }
    let Some(layout) = data["grid_layout"].as_object() else {
        fail!("grid_layout must be an object");
    };
    let Some(entries) = data["frames"].as_object() else {
        fail!("frames must be an object");
    };
    let mut frames = BTreeMap::new();
    for (key, frame) in entries {
        let Some(regions) = frame.get("regions").and_then(Value::as_array) else {
            fail!("frames.{key}.regions must be a list");
        };
        let angle = frame
            .get("angle")
            .and_then(Value::as_u64)
            .or_else(|| key.parse().ok());
        let Some(angle) = angle else {
            fail!("frame key '{key}' is not a valid integer");
        };
        let regions = regions
            .iter()
            .enumerate()
            .map(|(index, region)| parse_region(region, &format!("frames.{key}.regions[{index}]")))
            .collect::<Result<_>>()?;
        frames.insert(angle as usize, regions);
    }
    Ok(RegionMap {
        reference_xp: data["reference_xp"].as_str().unwrap_or_default().to_owned(),
        semantic_layer: data["semantic_layer"].as_u64().unwrap_or(2) as usize,
        frame_width: positive(data.get("frame_w"), "frame_w")?,
        frame_height: positive(data.get("frame_h"), "frame_h")?,
        angles: match layout.get("angles") {
            None => 8,
            angles => positive(angles, "grid_layout.angles")?,
        },
        frames,
    })
}

fn parse_region(region: &Value, place: &str) -> Result<Region> {
    for key in ["name", "bbox", "confidence", "palette_roles"] {
        if region.get(key).is_none() {
            fail!("{place} missing key: '{key}'");
        }
    }
    let Some(name) = region["name"].as_str() else {
        fail!("{place}.name must be a string");
    };
    let bounds = region["bbox"].as_array();
    if !bounds.is_some_and(|bounds| bounds.len() == 4 && bounds.iter().all(Value::is_i64)) {
        fail!("{place}.bbox must be [int, int, int, int]");
    }
    let mut cells = Vec::new();
    for cell in region["semantic_cells"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (cell["x"].as_u64(), cell["y"].as_u64()) else {
            fail!("{place} has a cell without place");
        };
        cells.push((x as usize, y as usize));
    }
    Ok(Region {
        name: name.to_owned(),
        confidence: python_text(&region["confidence"]),
        source_layer: region["source_layer"].as_u64().map(|layer| layer as usize),
        slot: region["slot_affinity"]
            .as_str()
            .unwrap_or("body")
            .to_owned(),
        cells,
    })
}
