//! Reads and checks the JSON files of the inspector repository
//! (`docs/research/ascii/semantic_maps`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::contract::{
    CellKind, Contract, Custom, CustomEntry, CustomSheet, Layer, Place, RoleGrid, Totals, Unit,
};
use crate::sheet::{Sheet, file_sha256};
use crate::text::python_text;
use crate::{Error, Result, fail};

const ASSIGNMENT_SCHEMA: &str = "fl4162.upstream_xp_coordinate_assignment_input.v1";
const DECISION_SCHEMA: &str = "fl4162.upstream_xp_cell_role_decision.v2";

/// Angle, frame, row, first column, length.
type Span = (usize, usize, usize, usize, usize);

#[derive(Deserialize)]
struct Card {
    source_key: Option<String>,
    card_id: Option<String>,
    #[serde(default)]
    hand: Hand,
    #[serde(default)]
    cells: CardCells,
    #[serde(default)]
    glyph_similarity: Matches,
}

#[derive(Default, Deserialize)]
struct CardCells {
    frame_wh: Option<(usize, usize)>,
}

#[derive(Default, Deserialize)]
struct Matches {
    #[serde(default)]
    exact_matches: Vec<Value>,
    #[serde(default)]
    near_matches: Vec<Value>,
}

#[derive(Default, Clone, Deserialize)]
struct Hand {
    status: Option<String>,
    corrected_label: Option<String>,
    note: Option<String>,
    pre_guess: Option<String>,
    pre_source: Option<String>,
}

#[derive(Deserialize)]
struct LayerDecision {
    source_key: String,
    #[serde(default)]
    composite_roles: Vec<String>,
}

#[derive(Deserialize)]
struct ReviewPacket {
    #[serde(default)]
    reviewed: Vec<Verdict>,
}

#[derive(Deserialize)]
struct Verdict {
    card_id: String,
    queue_class: Option<String>,
    #[serde(default)]
    agent_verdict: AgentVerdict,
}

#[derive(Default, Deserialize)]
struct AgentVerdict {
    #[serde(default)]
    proposed_roles: Vec<String>,
    #[serde(default)]
    unresolved: bool,
    #[serde(default)]
    contradictions: Vec<Value>,
    #[serde(default)]
    topology_note: String,
}

#[derive(Deserialize)]
struct Topology {
    #[serde(default)]
    contracts: BTreeMap<String, FamilyTopology>,
}

#[derive(Deserialize)]
struct FamilyTopology {
    #[serde(default)]
    per_card: Vec<CardTopology>,
    #[serde(default)]
    role_name_conflicts: Vec<RoleConflict>,
}

#[derive(Deserialize)]
struct CardTopology {
    card_id: String,
    classification: Option<String>,
}

#[derive(Deserialize)]
struct RoleConflict {
    #[serde(default)]
    members: Vec<CardTopology>,
}

#[derive(Deserialize)]
struct Manifest {
    authority: bool,
    is_proposal: bool,
    shards: Vec<Shard>,
    totals: ManifestTotals,
}

#[derive(Deserialize)]
struct Shard {
    path: String,
    records: usize,
    sha256: String,
}

#[derive(Deserialize)]
struct ManifestTotals {
    layers: u64,
    engine_metadata_layers: u64,
    raw_cells: u64,
    visible_cells: u64,
}

#[derive(Deserialize)]
struct Freeze {
    frozen: bool,
    is_proposal: bool,
    runtime_authoritative: bool,
    contract_authority: String,
    source_hashes: FreezeHashes,
}

#[derive(Deserialize)]
struct FreezeHashes {
    cell_contract_manifest_sha256: String,
    cell_role_decisions_sha256: String,
}

#[derive(Deserialize)]
struct ReviewQueue {
    authority: bool,
    is_proposal: bool,
    review_units: Vec<ReviewUnit>,
}

#[derive(Deserialize)]
struct ReviewUnit {
    review_unit_id: String,
    decision_state: String,
    source_layer_sha256: String,
    representative_source_key: String,
    member_source_keys: Vec<String>,
    frame_geometry: Geometry,
    decision_record: Option<Value>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
struct Geometry {
    angles: usize,
    frames_per_angle: usize,
    frame_width: usize,
    frame_height: usize,
}

#[derive(Deserialize)]
struct Record {
    source_key: String,
    raw_layer_index: usize,
    source_xp: SourceXp,
    frame_geometry: Geometry,
    coverage: Coverage,
    cell_values: Vec<CellValue>,
    /// Angle, frame, row, first column, length, number of the value.
    cell_spans: Vec<(usize, usize, usize, usize, usize, usize)>,
    #[serde(default)]
    hand_evidence: Hand,
    #[serde(default)]
    layer_semantics: LayerSemantics,
    #[serde(default)]
    actor_visual_profile_implication: Implication,
    #[serde(default)]
    exceptions: Exceptions,
}

#[derive(Deserialize)]
struct SourceXp {
    path: String,
    sha256: String,
    raw_layer_sha256: String,
}

#[derive(Deserialize)]
struct Coverage {
    raw_cells: usize,
}

#[derive(Deserialize)]
struct CellValue {
    cell_type: String,
    render_operation: String,
    raw: RawCell,
}

#[derive(Deserialize)]
struct RawCell {
    glyph: u32,
    fg: [u8; 3],
    bg: [u8; 3],
}

#[derive(Default, Deserialize)]
struct LayerSemantics {
    #[serde(default)]
    candidate_roles: Vec<String>,
    review_state: Option<String>,
    topology_class: Option<String>,
}

#[derive(Default, Deserialize)]
struct Implication {
    #[serde(default)]
    candidate_roles: Vec<String>,
    state: Option<String>,
}

#[derive(Default, Deserialize)]
struct Exceptions {
    #[serde(default)]
    contradictions: Vec<Value>,
    #[serde(default)]
    glyph_exact_matches: Vec<Value>,
    #[serde(default)]
    glyph_near_matches: Vec<Value>,
    #[serde(default)]
    topology_note: String,
}

#[derive(Deserialize)]
struct Decision {
    schema: String,
    authority: bool,
    is_proposal: bool,
    review_unit_id: String,
    source_layer_sha256: String,
    frame_geometry: Geometry,
    member_source_keys: Vec<String>,
    cell_assignments: Vec<Assigned>,
    composition_review: CompositionReview,
    review_provenance: Provenance,
}

/// Angle, frame, row, first column, length, operation, roles.
#[derive(Deserialize)]
struct Assigned(usize, usize, usize, usize, usize, String, Vec<String>);

#[derive(Deserialize)]
struct CompositionReview {
    verified_against_upstream_ref: bool,
}

#[derive(Deserialize)]
struct Provenance {
    #[serde(default)]
    evidence_refs: Vec<Value>,
    #[serde(default)]
    decision: String,
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = std::fs::read(path).map_err(|error| {
        Error(format!(
            "missing read-only input: {} ({error})",
            path.display()
        ))
    })?;
    serde_json::from_slice(&bytes)
        .map_err(|error| Error(format!("malformed JSON {}: {error}", path.display())))
}

fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    let file = std::fs::File::open(path).map_err(|error| {
        Error(format!(
            "missing read-only input: {} ({error})",
            path.display()
        ))
    })?;
    let mut rows = Vec::new();
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line =
            line.map_err(|error| Error(format!("cannot read {}: {error}", path.display())))?;
        if !line.trim().is_empty() {
            rows.push(serde_json::from_str(&line).map_err(|error| {
                Error(format!(
                    "{}:{}: malformed JSONL: {error}",
                    path.display(),
                    index + 1
                ))
            })?);
        }
    }
    Ok(rows)
}

/// Reads the evidence in `maps` and the cell contract in `cells`, and checks that they agree.
/// With `sheets`, the folder of the .xp files, also that they describe these files.
pub fn read(maps: &Path, cells: &Path, sheets: Option<&Path>) -> Result<Contract> {
    let cards: HashMap<String, Card> =
        read_lines::<Card>(&maps.join("layer_evidence_cards.jsonl"))?
            .into_iter()
            .map(|card| {
                (
                    card.source_key
                        .clone()
                        .or(card.card_id.clone())
                        .unwrap_or_default(),
                    card,
                )
            })
            .collect();
    let decisions: HashMap<String, LayerDecision> =
        read_lines::<LayerDecision>(&maps.join("source_layer_review_decisions.jsonl"))?
            .into_iter()
            .map(|decision| (decision.source_key.clone(), decision))
            .collect();
    let packet: ReviewPacket = read_json(&maps.join("manual_candidate_review.json"))?;
    let verdicts: HashMap<String, Verdict> = packet
        .reviewed
        .into_iter()
        .map(|row| (row.card_id.clone(), row))
        .collect();
    let topology: Topology = read_json(&maps.join("family_topology_contracts.json"))?;
    let mut classes = HashMap::new();
    let mut conflicts = BTreeSet::new();
    for family in topology.contracts.into_values() {
        classes.extend(
            family
                .per_card
                .into_iter()
                .map(|card| (card.card_id, card.classification)),
        );
        let members = family
            .role_name_conflicts
            .into_iter()
            .flat_map(|conflict| conflict.members);
        conflicts.extend(members.map(|member| member.card_id));
    }

    let manifest_path = cells.join("manifest.json");
    let manifest: Manifest = read_json(&manifest_path)?;
    if manifest.authority || !manifest.is_proposal {
        fail!("full-cell ledger must be authority:false proposal");
    }
    let records = read_records(cells, &manifest)?;
    let queue: ReviewQueue = read_json(&cells.join("review_queue.json"))?;
    if queue.authority || !queue.is_proposal {
        fail!("cell review queue must be authority:false proposal");
    }
    let decisions_path = cells.join("cell_role_decisions.jsonl");
    let authority = read_freeze(cells, &manifest_path, &decisions_path)?;
    let mut cell_decisions = BTreeMap::new();
    for decision in read_lines::<Decision>(&decisions_path)? {
        let id = decision.review_unit_id.clone();
        if cell_decisions.insert(id.clone(), decision).is_some() {
            fail!("duplicate review_unit_id: {id}");
        }
    }

    let mut units = Vec::new();
    let mut unit_of = HashMap::new();
    for unit in queue.review_units {
        let decision = cell_decisions.remove(&unit.review_unit_id);
        if decision.is_some() != unit.decision_record.is_some() {
            fail!("full-cell decisions do not match the generated review queue");
        }
        for key in &unit.member_source_keys {
            if unit_of.insert(key.clone(), units.len()).is_some() {
                fail!("duplicate full-cell review membership: {key}");
            }
        }
        units.push(read_unit(unit, decision, &records)?);
    }
    if !cell_decisions.is_empty() {
        fail!("full-cell decisions do not match the generated review queue");
    }
    if unit_of.len() != records.len() || !records.keys().all(|key| unit_of.contains_key(key)) {
        fail!("full-cell review queue does not cover the ledger exactly");
    }

    let mut layers = Vec::new();
    for record in records.values() {
        let key = &record.source_key;
        let unit = unit_of[key];
        check_record(record, &units[unit])?;
        let evidence = Evidence {
            card: cards.get(key),
            decision: decisions.get(key),
            verdict: verdicts.get(key),
            class: classes.get(key).cloned().flatten(),
            role_conflict: conflicts.contains(key),
        };
        layers.push(join(record, unit, evidence));
    }
    layers.sort_by(|a, b| (&a.sheet, a.index).cmp(&(&b.sheet, b.index)));
    if let Some(folder) = sheets {
        check_sheets(folder, &records)?;
    }
    let sheet_names: BTreeSet<&str> = layers.iter().map(|layer| layer.sheet.as_str()).collect();
    Ok(Contract {
        authority,
        totals: Totals {
            sheets: sheet_names.len() as u64,
            layers: manifest.totals.layers,
            visual_layers: cards.len() as u64,
            metadata_layers: manifest.totals.engine_metadata_layers,
            raw_cells: manifest.totals.raw_cells,
            visible_cells: manifest.totals.visible_cells,
        },
        layers,
        units,
        custom: Custom::default(),
    })
}

fn read_records(cells: &Path, manifest: &Manifest) -> Result<BTreeMap<String, Record>> {
    let mut records = BTreeMap::new();
    for shard in &manifest.shards {
        let path = cells.join(&shard.path);
        if file_sha256(&path)? != shard.sha256 {
            fail!("full-cell ledger shard hash mismatch: {}", path.display());
        }
        let rows: Vec<Record> = read_lines(&path)?;
        if rows.len() != shard.records {
            fail!("full-cell ledger shard count mismatch: {}", path.display());
        }
        for record in rows {
            let key = record.source_key.clone();
            if records.insert(key.clone(), record).is_some() {
                fail!("duplicate full-cell ledger key: {key}");
            }
        }
    }
    if records.len() as u64 != manifest.totals.layers {
        fail!("full-cell ledger record count does not match manifest");
    }
    Ok(records)
}

/// Checks the hashes the contract was frozen with; returns who stands behind it.
fn read_freeze(cells: &Path, manifest: &Path, decisions: &Path) -> Result<String> {
    let freeze: Freeze = read_json(&cells.join("family_contract_freeze.json"))?;
    if !freeze.frozen
        || freeze.is_proposal
        || freeze.runtime_authoritative
        || freeze.contract_authority != "reviewed_upstream_source_contract"
    {
        fail!("family contract freeze has an invalid authority boundary");
    }
    if freeze.source_hashes.cell_contract_manifest_sha256 != file_sha256(manifest)? {
        fail!("family contract freeze manifest hash mismatch");
    }
    if freeze.source_hashes.cell_role_decisions_sha256 != file_sha256(decisions)? {
        fail!("family contract freeze cell-decision hash mismatch");
    }
    Ok(freeze.contract_authority)
}

/// One entry per cell of a layer, filled from spans that must not overlap.
struct Cover<T> {
    shape: [usize; 4],
    cells: Vec<Option<T>>,
}

impl<T: Copy> Cover<T> {
    fn new(geometry: Geometry) -> Self {
        let shape = [
            geometry.angles,
            geometry.frames_per_angle,
            geometry.frame_width,
            geometry.frame_height,
        ];
        Self {
            shape,
            cells: vec![None; shape.iter().product()],
        }
    }

    fn index(&self, [angle, frame, y, x]: Place) -> Option<usize> {
        let [angles, frames, width, height] = self.shape;
        (angle < angles && frame < frames && y < height && x < width)
            .then(|| ((angle * frames + frame) * height + y) * width + x)
    }

    fn fill(
        &mut self,
        owner: &str,
        (angle, frame, y, start, length): Span,
        value: T,
    ) -> Result<()> {
        for x in start..start + length {
            let place = [angle, frame, y, x];
            match self.index(place).map(|index| &mut self.cells[index]) {
                Some(cell @ None) => *cell = Some(value),
                Some(_) => fail!("{owner}: overlapping {place:?}"),
                None => fail!("{owner}: {place:?} lies outside the layer"),
            }
        }
        Ok(())
    }

    fn at(&self, place: Place) -> Option<T> {
        self.cells[self.index(place)?]
    }
}

/// The value of every cell of the record.
fn expand(record: &Record) -> Result<Cover<usize>> {
    let key = &record.source_key;
    let mut cover = Cover::new(record.frame_geometry);
    for &(angle, frame, y, x, length, value) in &record.cell_spans {
        if value >= record.cell_values.len() {
            fail!("{key}: invalid cell value id");
        }
        cover.fill(key, (angle, frame, y, x, length), value)?;
    }
    let covered = cover.cells.iter().flatten().count();
    if covered != record.coverage.raw_cells || covered != cover.cells.len() {
        fail!(
            "{key}: expanded {covered} cells != {}",
            record.coverage.raw_cells
        );
    }
    Ok(cover)
}

fn read_unit(
    unit: ReviewUnit,
    decision: Option<Decision>,
    records: &BTreeMap<String, Record>,
) -> Result<Unit> {
    let id = &unit.review_unit_id;
    let Some(record) = records.get(&unit.representative_source_key) else {
        fail!(
            "missing full-cell ledger record: {}",
            unit.representative_source_key
        );
    };
    if let Some(decision) = &decision {
        check_decision(&unit, decision)?;
    }
    let values = expand(record)?;
    let mut assigned = Cover::new(record.frame_geometry);
    for (index, row) in decision
        .iter()
        .flat_map(|d| d.cell_assignments.iter().enumerate())
    {
        assigned.fill(id, (row.0, row.1, row.2, row.3, row.4), index)?;
    }
    let grid = RoleGrid::build(values.shape, |place| {
        let value = &record.cell_values[values.at(place).unwrap_or_default()];
        let visible = value.cell_type != "transparent";
        let mut kind = CellKind {
            operation: value.render_operation.clone(),
            visible,
            roles: vec![],
        };
        if let Some(decision) = &decision {
            let Some(index) = assigned.at(place) else {
                fail!("{id}: assignment coverage mismatch at {place:?}");
            };
            let Assigned(.., operation, roles) = &decision.cell_assignments[index];
            if *operation != kind.operation {
                fail!("{id}: render operation mismatch at {place:?}");
            }
            if visible == roles.is_empty() {
                fail!("{id}: visible cells need roles, transparent ones have none: {place:?}");
            }
            kind.roles = roles.clone();
        }
        Ok(kind)
    })?;
    Ok(Unit {
        decided: decision.is_some(),
        id: unit.review_unit_id,
        state: unit.decision_state,
        layer_sha256: unit.source_layer_sha256,
        grid,
    })
}

fn check_decision(unit: &ReviewUnit, decision: &Decision) -> Result<()> {
    let id = &unit.review_unit_id;
    if decision.schema != DECISION_SCHEMA {
        fail!("{id}: wrong decision schema");
    }
    if decision.authority || !decision.is_proposal {
        fail!("{id}: decision must be authority:false proposal");
    }
    if decision.source_layer_sha256 != unit.source_layer_sha256 {
        fail!("{id}: source layer fingerprint mismatch");
    }
    if decision.frame_geometry != unit.frame_geometry {
        fail!("{id}: frame geometry mismatch");
    }
    let mut members = decision.member_source_keys.clone();
    members.sort();
    if members != unit.member_source_keys {
        fail!("{id}: exact-match member set mismatch");
    }
    if !decision.composition_review.verified_against_upstream_ref {
        fail!("{id}: upstream composition review not verified");
    }
    let provenance = &decision.review_provenance;
    if provenance.evidence_refs.is_empty() || provenance.decision.is_empty() {
        fail!("{id}: review provenance incomplete");
    }
    Ok(())
}

/// Checks that the cells of the unit are those of this member.
fn check_record(record: &Record, unit: &Unit) -> Result<()> {
    let key = &record.source_key;
    if record.source_xp.raw_layer_sha256 != unit.layer_sha256 {
        fail!("{key}: source layer fingerprint mismatch");
    }
    let values = expand(record)?;
    for place in unit.grid.places() {
        let value = values.at(place).map(|value| &record.cell_values[value]);
        let same = value
            .zip(unit.grid.kind(place))
            .is_some_and(|(value, kind)| {
                value.render_operation == kind.operation
                    && (value.cell_type != "transparent") == kind.visible
            });
        if !same {
            fail!("{key}: the cell at {place:?} differs from its review unit");
        }
    }
    Ok(())
}

/// Checks that the records describe the sheets in `folder`, cell by cell.
fn check_sheets(folder: &Path, records: &BTreeMap<String, Record>) -> Result<()> {
    let mut sheets: HashMap<&str, Sheet> = HashMap::new();
    for (key, record) in records {
        let path = folder.join(file_name(&record.source_xp.path));
        if !sheets.contains_key(record.source_xp.path.as_str()) {
            if file_sha256(&path)? != record.source_xp.sha256 {
                fail!("source XP hash mismatch for {key}: {}", path.display());
            }
            sheets.insert(&record.source_xp.path, Sheet::read(&path)?);
        }
        let Some(layer) = sheets[record.source_xp.path.as_str()]
            .layers
            .get(record.raw_layer_index)
        else {
            fail!("{key}: the sheet has no such layer");
        };
        if layer.sha256() != record.source_xp.raw_layer_sha256 {
            fail!("{key}: source layer fingerprint mismatch");
        }
        let size = record.frame_geometry;
        for &(angle, frame, y, start, length, value) in &record.cell_spans {
            let raw = &record.cell_values[value].raw;
            for x in start..start + length {
                let cell = layer.get(frame * size.frame_width + x, angle * size.frame_height + y);
                if cell.map(|cell| (cell.glyph, cell.fg, cell.bg))
                    != Some((raw.glyph, raw.fg, raw.bg))
                {
                    fail!(
                        "{key}: the ledger and the sheet differ at {:?}",
                        [angle, frame, y, x]
                    );
                }
            }
        }
    }
    Ok(())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

struct Evidence<'a> {
    card: Option<&'a Card>,
    decision: Option<&'a LayerDecision>,
    verdict: Option<&'a Verdict>,
    class: Option<String>,
    role_conflict: bool,
}

/// The first list that is not empty.
fn first<T: Clone>(lists: &[Option<&Vec<T>>]) -> Vec<T> {
    lists
        .iter()
        .flatten()
        .find(|list| !list.is_empty())
        .map_or_else(Vec::new, |list| list.to_vec())
}

/// Collects what the files say about one layer.
fn join(record: &Record, unit: usize, evidence: Evidence) -> Layer {
    let Evidence {
        card,
        decision,
        verdict,
        class,
        role_conflict,
    } = evidence;
    let agent = verdict.map(|row| &row.agent_verdict);
    let semantics = &record.layer_semantics;
    let implication = &record.actor_visual_profile_implication;
    let hand = card
        .map_or(&record.hand_evidence, |card| &card.hand)
        .clone();
    let class = class.or_else(|| semantics.topology_class.clone());
    let mut blockers = Vec::new();
    if let Some(name @ ("unresolved" | "rejected")) = class.as_deref() {
        blockers.push(format!("unowned:{name}"));
    }
    if agent.is_some_and(|agent| agent.unresolved) {
        blockers.push("unresolved_proposal".to_owned());
    }
    if role_conflict {
        blockers.push("role_name_conflict".to_owned());
    }
    if agent.is_some_and(|agent| agent.proposed_roles.len() > 1) {
        blockers.push("composite_layer".to_owned());
    }
    let shown = |values: Vec<Value>| values.iter().map(python_text).collect();
    let note = agent
        .map(|agent| &agent.topology_note)
        .filter(|note| !note.is_empty());
    let file = file_name(&record.source_xp.path);
    let geometry = record.frame_geometry;
    Layer {
        key: record.source_key.clone(),
        sheet: file.strip_suffix(".xp").unwrap_or(file).to_owned(),
        source_path: record.source_xp.path.clone(),
        source_sha256: record.source_xp.sha256.clone(),
        index: record.raw_layer_index,
        frame_size: card
            .and_then(|card| card.cells.frame_wh)
            .unwrap_or((geometry.frame_width, geometry.frame_height)),
        unit: Some(unit),
        hand_status: hand.status,
        hand_label: hand.corrected_label,
        hand_note: hand.note,
        machine_guess: hand.pre_guess,
        machine_guess_source: hand.pre_source,
        proposed_roles: first(&[
            decision.map(|decision| &decision.composite_roles),
            agent.map(|agent| &agent.proposed_roles),
            Some(&semantics.candidate_roles),
            Some(&implication.candidate_roles),
        ]),
        topology_class: class,
        queue_class: verdict
            .and_then(|row| row.queue_class.clone())
            .or_else(|| semantics.review_state.clone())
            .or_else(|| implication.state.clone()),
        blockers,
        exact_matches: shown(first(&[
            card.map(|card| &card.glyph_similarity.exact_matches),
            Some(&record.exceptions.glyph_exact_matches),
        ])),
        near_matches: shown(first(&[
            card.map(|card| &card.glyph_similarity.near_matches),
            Some(&record.exceptions.glyph_near_matches),
        ])),
        contradictions: shown(first(&[
            agent.map(|agent| &agent.contradictions),
            Some(&record.exceptions.contradictions),
        ])),
        topology_note: note.unwrap_or(&record.exceptions.topology_note).clone(),
    }
}

/// Reads `custom_source_contract.json` and checks it against the sheets in `folder`.
pub fn read_custom(path: &Path, folder: &Path) -> Result<Custom> {
    #[derive(Deserialize)]
    struct File {
        schema: String,
        authority: bool,
        source_owner: String,
        entry_count: usize,
        entries: Vec<CustomEntry>,
    }
    let file: File = read_json(path)?;
    if file.schema != "actor_visual_custom_source_contract/v1" {
        fail!("{} has the wrong schema", path.display());
    }
    if file.entry_count != file.entries.len() {
        fail!(
            "{} does not have {} entries",
            path.display(),
            file.entry_count
        );
    }
    let mut sheets = Vec::new();
    for contract in file.entries {
        let id = &contract.source_xp_id;
        let sheet_path = folder.join(file_name(&contract.source_xp));
        if file_sha256(&sheet_path)? != contract.source_sha256 {
            fail!("source XP hash mismatch for {id}: {}", sheet_path.display());
        }
        let sheet = Sheet::read(&sheet_path)?;
        if contract.visual_layer_index >= sheet.layers.len() {
            fail!(
                "{id}: the sheet has no layer {}",
                contract.visual_layer_index
            );
        }
        sheets.push(CustomSheet {
            layers: sheet.layers.len(),
            frame_size: frame_size(&sheet),
            contract,
        });
    }
    Ok(Custom {
        authority: file.authority,
        owner: file.source_owner,
        sheets,
    })
}

/// The size of a frame by the numbers in layer 0.
pub fn frame_size(sheet: &Sheet) -> (usize, usize) {
    let (Some(atlas), Some(layer)) = (sheet.atlas(), sheet.layers.first()) else {
        return (1, 1);
    };
    let columns = atlas.projections * atlas.animations.iter().sum::<usize>().max(1);
    (
        (layer.width / columns).max(1),
        (layer.height / atlas.angles).max(1),
    )
}

#[derive(Deserialize)]
struct Assignment {
    schema: String,
    #[serde(default)]
    source_key: String,
    #[serde(default)]
    source_layer_sha256: String,
    source_contract: Option<SourceContract>,
    /// Angle, frame, row, first column, length, roles.
    semantic_spans: Vec<(usize, usize, usize, usize, usize, Vec<String>)>,
}

#[derive(Deserialize)]
struct SourceContract {
    #[serde(default)]
    source_xp_path: String,
    #[serde(default)]
    contract_decision: Value,
}

/// Reads proposed roles for the cells of one layer. They must cover exactly the visible cells
/// of a layer whose review asked for them. Returns the key of the layer and its roles.
pub fn read_assignment(path: &Path, contract: &Contract) -> Result<(String, RoleGrid)> {
    build_assignment(path, contract)
        .map_err(|error| Error(format!("invalid assignment preview: {error}")))
}

fn build_assignment(path: &Path, contract: &Contract) -> Result<(String, RoleGrid)> {
    let assignment: Assignment = read_json(path)?;
    if assignment.schema != ASSIGNMENT_SCHEMA {
        fail!("coordinate assignment has wrong schema");
    }
    let key = &assignment.source_key;
    let Some((layer, unit)) = contract
        .layer(key)
        .and_then(|layer| Some((layer, contract.unit(layer)?)))
    else {
        fail!("assignment preview has unknown source key: {key}");
    };
    if !matches!(
        unit.state.as_str(),
        "needs_cell_role_segmentation" | "needs_source_contract"
    ) {
        fail!("{}: assignment preview refuses {}", unit.id, unit.state);
    }
    if assignment.source_layer_sha256 != unit.layer_sha256 {
        fail!("coordinate assignment source fingerprint mismatch");
    }
    if unit.state == "needs_source_contract" {
        let Some(source) = &assignment.source_contract else {
            fail!("source-contract unit requires source_contract");
        };
        if source.source_xp_path != layer.source_path {
            fail!("source-contract XP path mismatch");
        }
        if matches!(&source.contract_decision, Value::Null) || source.contract_decision == "" {
            fail!("source-contract decision is missing");
        }
    }
    let grid = &unit.grid;
    let mut cover = Cover {
        shape: [grid.angles, grid.frames, grid.width, grid.height],
        cells: vec![None; grid.len()],
    };
    let mut roles = Vec::new();
    for (angle, frame, y, x, length, names) in assignment.semantic_spans {
        if length < 1 || names.is_empty() || names.iter().any(|name| name.trim().is_empty()) {
            fail!("coordinate assignment span has invalid semantics");
        }
        cover.fill(
            "coordinate assignment",
            (angle, frame, y, x, length),
            roles.len(),
        )?;
        let mut unique: Vec<String> = Vec::new();
        for name in names.iter().map(|name| name.trim()) {
            if !unique.iter().any(|known| known == name) {
                unique.push(name.to_owned());
            }
        }
        roles.push(unique);
    }
    let preview = RoleGrid::build(cover.shape, |place| {
        let Some(kind) = grid.kind(place) else {
            fail!("{key}: the data file is damaged");
        };
        let names = cover.at(place).map(|index: usize| roles[index].clone());
        if names.is_some() != kind.visible {
            fail!("coordinate semantic coverage mismatch at {place:?}");
        }
        Ok(CellKind {
            roles: names.unwrap_or_default(),
            ..kind.clone()
        })
    })?;
    Ok((key.clone(), preview))
}
