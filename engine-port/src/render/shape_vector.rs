//! Alex Harri shape-vector glyph matching with the upstream default alphabet.
//!
//! This uses the real `default.json` alphabet metadata:
//! - 95 printable ASCII glyph vectors
//! - 6 internal sampling circles
//! - 10 external sampling circles
//! - directional crunch affects-mapping
//!
//! The runtime path stays CPU-side: [`ShapeVectorAnalyzer`] samples cells and picks
//! their glyphs. It is pure, so rows can be analyzed in parallel.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use bevy::prelude::*;
use image::{RgbaImage, load_from_memory};
use serde::Deserialize;

use crate::render::material::Material;
use crate::render::quantize::rgb555_to_rgb888;
use crate::render::sample_buffer::{Sample, SampleBuffer, spare_bits};

const DEFAULT_ALPHABET_JSON: &str = include_str!("alphabets/default.json");
const RUNTIME_FONT_PNG: &[u8] = include_bytes!("../../assets/fonts/cp437_10x16.png");
const GOLDEN_ANGLE: f32 = 3.883_222;
const DEFAULT_SAMPLING_QUALITY: usize = 8;
const RUNTIME_FONT_CHAR_WIDTH: u32 = 10;
const RUNTIME_FONT_CHAR_HEIGHT: u32 = 16;

#[derive(Debug, Clone, Copy)]
pub struct CharacterEntry {
    pub glyph: u8,
    pub vector: [f32; 6],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SamplingPoint {
    x: f32,
    y: f32,
}

#[derive(Debug, Clone)]
pub struct ShapeVectorAlphabetData {
    entries: Vec<CharacterEntry>,
    sampling_points: [SamplingPoint; 6],
    external_points: Vec<SamplingPoint>,
    affects_mapping: [Vec<usize>; 6],
    circle_radius: f32,
}

#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeVectorAlphabetId {
    Default,
    Minimal,
}

impl ShapeVectorAlphabetId {
    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::Minimal,
            Self::Minimal => Self::Default,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Minimal => "minimal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeVectorMode {
    OriginalOnly,
    Combined,
    HarriPriority,
}

impl ShapeVectorMode {
    pub fn next(self) -> Self {
        match self {
            Self::OriginalOnly => Self::Combined,
            Self::Combined => Self::HarriPriority,
            Self::HarriPriority => Self::OriginalOnly,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OriginalOnly => "original_only",
            Self::Combined => "combined",
            Self::HarriPriority => "harri_priority",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "original_only" | "original" => Some(Self::OriginalOnly),
            "combined" | "original_edges" => Some(Self::Combined),
            "harri_priority" | "harri" => Some(Self::HarriPriority),
            _ => None,
        }
    }
}

#[derive(Resource, Debug)]
pub struct ShapeVectorAlphabetRegistry {
    default: ShapeVectorAlphabetData,
    minimal: ShapeVectorAlphabetData,
}

#[derive(Deserialize)]
struct AlphabetJson {
    metadata: AlphabetMetadataJson,
    characters: Vec<CharacterJson>,
}

#[derive(Deserialize)]
struct AlphabetMetadataJson {
    #[serde(rename = "samplingConfig")]
    sampling_config: SamplingConfigJson,
}

#[derive(Deserialize)]
struct SamplingConfigJson {
    points: Vec<PointJson>,
    #[serde(rename = "externalPoints", default)]
    external_points: Vec<PointJson>,
    #[serde(rename = "affectsMapping", default)]
    affects_mapping: Vec<Vec<usize>>,
    #[serde(rename = "circleRadius")]
    circle_radius: f32,
}

#[derive(Deserialize)]
struct PointJson {
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct CharacterJson {
    char: String,
    vector: [f32; 6],
}

fn default_alphabet() -> &'static ShapeVectorAlphabetData {
    static DEFAULT_ALPHABET: OnceLock<ShapeVectorAlphabetData> = OnceLock::new();
    DEFAULT_ALPHABET.get_or_init(parse_default_alphabet)
}

fn parse_default_alphabet() -> ShapeVectorAlphabetData {
    let parsed: AlphabetJson =
        serde_json::from_str(DEFAULT_ALPHABET_JSON).expect("default Alex Harri alphabet JSON");

    let entries = build_runtime_font_entries(&parsed.characters).unwrap_or_else(|| {
        parsed
            .characters
            .iter()
            .map(|entry| {
                let glyph = entry
                    .char
                    .bytes()
                    .next()
                    .expect("alphabet character must be a single-byte ASCII glyph");
                CharacterEntry {
                    glyph,
                    vector: entry.vector,
                }
            })
            .collect::<Vec<_>>()
    });

    let sampling_points = parsed
        .metadata
        .sampling_config
        .points
        .into_iter()
        .map(|p| SamplingPoint { x: p.x, y: p.y })
        .collect::<Vec<_>>()
        .try_into()
        .expect("default alphabet must define exactly 6 internal sampling points");

    let external_points = parsed
        .metadata
        .sampling_config
        .external_points
        .into_iter()
        .map(|p| SamplingPoint { x: p.x, y: p.y })
        .collect::<Vec<_>>();

    let affects_mapping = parsed
        .metadata
        .sampling_config
        .affects_mapping
        .try_into()
        .expect("default alphabet must define exactly 6 affects mappings");

    ShapeVectorAlphabetData {
        entries,
        sampling_points,
        external_points,
        affects_mapping,
        circle_radius: parsed.metadata.sampling_config.circle_radius,
    }
}

impl Default for ShapeVectorAlphabetRegistry {
    fn default() -> Self {
        let default = default_alphabet().clone();
        let minimal = build_minimal_alphabet(&default);
        Self { default, minimal }
    }
}

impl ShapeVectorAlphabetRegistry {
    pub fn get(&self, id: ShapeVectorAlphabetId) -> &ShapeVectorAlphabetData {
        match id {
            ShapeVectorAlphabetId::Default => &self.default,
            ShapeVectorAlphabetId::Minimal => &self.minimal,
        }
    }
}

fn build_minimal_alphabet(default: &ShapeVectorAlphabetData) -> ShapeVectorAlphabetData {
    let wanted: BTreeSet<u8> = b" .:-=+*#%@".iter().copied().collect();
    let entries = default
        .entries
        .iter()
        .copied()
        .filter(|entry| wanted.contains(&entry.glyph))
        .collect::<Vec<_>>();
    ShapeVectorAlphabetData {
        entries,
        sampling_points: default.sampling_points,
        external_points: default.external_points.clone(),
        affects_mapping: default.affects_mapping.clone(),
        circle_radius: default.circle_radius,
    }
}

fn build_runtime_font_entries(characters: &[CharacterJson]) -> Option<Vec<CharacterEntry>> {
    let image = load_from_memory(RUNTIME_FONT_PNG).ok()?.to_rgba8();
    let alphabet_json: AlphabetJson = serde_json::from_str(DEFAULT_ALPHABET_JSON).ok()?;
    let points: [SamplingPoint; 6] = alphabet_json
        .metadata
        .sampling_config
        .points
        .into_iter()
        .map(|p| SamplingPoint { x: p.x, y: p.y })
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    let circle_radius = alphabet_json.metadata.sampling_config.circle_radius;

    Some(
        characters
            .iter()
            .map(|entry| {
                let glyph = entry
                    .char
                    .bytes()
                    .next()
                    .expect("alphabet character must be a single-byte ASCII glyph");
                CharacterEntry {
                    glyph,
                    vector: sample_runtime_font_glyph(&image, glyph, &points, circle_radius),
                }
            })
            .collect(),
    )
}

fn sample_runtime_font_glyph(
    image: &RgbaImage,
    glyph: u8,
    points: &[SamplingPoint; 6],
    circle_radius: f32,
) -> [f32; 6] {
    let glyph_x = (glyph as u32 % 16) * RUNTIME_FONT_CHAR_WIDTH;
    let glyph_y = (glyph as u32 / 16) * RUNTIME_FONT_CHAR_HEIGHT;
    let mut vector = [0.0f32; 6];
    for (idx, point) in points.iter().copied().enumerate() {
        vector[idx] = sample_runtime_font_region(image, glyph_x, glyph_y, point, circle_radius, 24);
    }
    vector
}

fn runtime_font_image() -> &'static RgbaImage {
    static RUNTIME_FONT_IMAGE: OnceLock<RgbaImage> = OnceLock::new();
    RUNTIME_FONT_IMAGE.get_or_init(|| {
        load_from_memory(RUNTIME_FONT_PNG)
            .expect("runtime font png")
            .to_rgba8()
    })
}

fn sample_runtime_font_region(
    image: &RgbaImage,
    glyph_x: u32,
    glyph_y: u32,
    point: SamplingPoint,
    circle_radius: f32,
    quality: usize,
) -> f32 {
    let center_x = glyph_x as f32 + point.x * RUNTIME_FONT_CHAR_WIDTH as f32;
    let center_y = glyph_y as f32 + point.y * RUNTIME_FONT_CHAR_HEIGHT as f32;
    let radius = circle_radius * RUNTIME_FONT_CHAR_WIDTH as f32;
    let mut total = 0.0f32;

    for i in 0..quality {
        let radial = (((i as f32) + 0.5) / quality as f32).sqrt() * radius;
        let angle = GOLDEN_ANGLE * i as f32;
        let px = (center_x + radial * angle.cos()).clamp(
            glyph_x as f32,
            (glyph_x + RUNTIME_FONT_CHAR_WIDTH - 1) as f32,
        );
        let py = (center_y + radial * angle.sin()).clamp(
            glyph_y as f32,
            (glyph_y + RUNTIME_FONT_CHAR_HEIGHT - 1) as f32,
        );
        let pixel = image.get_pixel(px.round() as u32, py.round() as u32);
        let r = pixel[0] as f32 / 255.0;
        let g = pixel[1] as f32 / 255.0;
        let b = pixel[2] as f32 / 255.0;
        let a = pixel[3] as f32 / 255.0;
        total += (0.2126 * r + 0.7152 * g + 0.0722 * b) * a;
    }

    total / quality as f32
}

/// One value of each of several neighboring cells, which are computed side by side.
type Lanes = [f32; LANES];

/// Cells that are sampled at once.
const LANES: usize = 8;

/// `x.powf(exponent)` for `x >= 0`, much faster if the exponent is a small multiple of 0.5.
#[inline(always)]
fn fast_powf(x: Lanes, exponent: f32) -> Lanes {
    let halves = exponent * 2.0;
    if !(0.0..=64.0).contains(&halves) || halves.fract() != 0.0 {
        return x.map(|x| x.powf(exponent));
    }
    let mut halves = halves as u32;
    let mut result = if halves & 1 == 1 {
        x.map(f32::sqrt)
    } else {
        [1.0; LANES]
    };
    halves >>= 1;
    let mut square = x;
    while halves > 0 {
        if halves & 1 == 1 {
            result = std::array::from_fn(|i| result[i] * square[i]);
        }
        square = square.map(|square| square * square);
        halves >>= 1;
    }
    result
}

/// Strengthen the differences between the components of each cell.
#[inline(always)]
fn crunch_vectors(vectors: &mut [Lanes; 6], exponent: f32) {
    let mut max = [0.0f32; LANES];
    for component in vectors.iter() {
        max = std::array::from_fn(|i| max[i].max(component[i]));
    }
    for component in vectors {
        let normalized = std::array::from_fn(|i| component[i] / max[i]);
        let enhanced = fast_powf(normalized, exponent);
        for i in 0..LANES {
            if max[i] > 1e-6 {
                component[i] = enhanced[i] * max[i];
            }
        }
    }
}

/// Weaken the components that have brighter surroundings.
#[inline(always)]
fn directional_crunch_vectors(
    vectors: &mut [Lanes; 6],
    external: &[Lanes],
    affects_mapping: &[Vec<usize>; 6],
    exponent: f32,
) {
    for (component, affecting) in vectors.iter_mut().zip(affects_mapping) {
        let mut context = [0.0f32; LANES];
        for &index in affecting {
            if let Some(external) = external.get(index) {
                context = std::array::from_fn(|i| context[i].max(external[i]));
            }
        }
        let normalized = std::array::from_fn(|i| component[i] / context[i]);
        let enhanced = fast_powf(normalized, exponent);
        for i in 0..LANES {
            if context[i] > component[i] && context[i] > 1e-6 {
                component[i] = enhanced[i] * context[i];
            }
        }
    }
}

fn vector_contrast(vector: &[f32; 6]) -> f32 {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &component in vector {
        min = min.min(component);
        max = max.max(component);
    }
    (max - min).max(0.0)
}

fn effective_distance_threshold(
    base_threshold: f32,
    contrast: f32,
    boost: f32,
    adaptive_enabled: bool,
) -> f32 {
    if adaptive_enabled {
        (base_threshold + contrast.max(0.0) * boost.max(0.0)).min(4.0)
    } else {
        base_threshold
    }
}

#[derive(Resource, Debug, Clone, Copy)]
pub struct ShapeVectorConfig {
    pub mode: ShapeVectorMode,
    pub alphabet: ShapeVectorAlphabetId,
    pub global_crunch_exponent: f32,
    pub directional_crunch_exponent: f32,
    pub distance_threshold: f32,
    pub contrast_adaptive_threshold_boost: f32,
    pub structural_fallback_distance_threshold: f32,
    pub structural_fallback_contrast_threshold: u16,
    pub sampling_quality: usize,
    pub enable_global_crunch: bool,
    pub enable_directional_crunch: bool,
    pub enable_contrast_adaptive_threshold: bool,
    pub enable_structural_fallback: bool,
}

impl Default for ShapeVectorConfig {
    fn default() -> Self {
        Self {
            mode: ShapeVectorMode::Combined,
            alphabet: ShapeVectorAlphabetId::Default,
            global_crunch_exponent: 2.5,
            directional_crunch_exponent: 6.0,
            distance_threshold: 0.08,
            contrast_adaptive_threshold_boost: 0.25,
            structural_fallback_distance_threshold: 0.22,
            structural_fallback_contrast_threshold: 96,
            sampling_quality: DEFAULT_SAMPLING_QUALITY,
            enable_global_crunch: true,
            enable_directional_crunch: true,
            enable_contrast_adaptive_threshold: false,
            enable_structural_fallback: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeVectorSkipReason {
    Clear,
    Underwater,
    DistanceThreshold,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeVectorDecision {
    pub glyph: Option<u8>,
    pub candidate_glyph: Option<u8>,
    pub distance: Option<f32>,
    pub skip_reason: Option<ShapeVectorSkipReason>,
}

impl ShapeVectorDecision {
    fn skipped(skip_reason: ShapeVectorSkipReason, distance: Option<f32>) -> Self {
        Self {
            glyph: None,
            candidate_glyph: None,
            distance,
            skip_reason: Some(skip_reason),
        }
    }

    fn accepted(glyph: u8, distance: f32) -> Self {
        Self {
            glyph: Some(glyph),
            candidate_glyph: Some(glyph),
            distance: Some(distance),
            skip_reason: None,
        }
    }

    fn threshold_rejected(glyph: u8, distance: f32) -> Self {
        Self {
            glyph: None,
            candidate_glyph: Some(glyph),
            distance: Some(distance),
            skip_reason: Some(ShapeVectorSkipReason::DistanceThreshold),
        }
    }

    pub fn resolve_fallback() -> Self {
        Self::default()
    }
}

#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct ShapeVectorFrameStats {
    pub total_cells: u32,
    pub semantic_gate_cells: u32,
    pub clear_skip_cells: u32,
    pub underwater_skip_cells: u32,
    pub threshold_skip_cells: u32,
    pub selector_match_cells: u32,
    pub selector_override_cells: u32,
    pub resolve_fallback_cells: u32,
    pub fallback_space_cells: u32,
    pub fallback_structural_cells: u32,
    pub final_space_cells: u32,
    pub final_non_space_cells: u32,
    pub colored_space_cells: u32,
    pub matched_distance_count: u32,
    pub threshold_distance_count: u32,
    pub matched_distance_sum: f32,
    pub threshold_distance_sum: f32,
    pub matched_distance_max: f32,
    pub threshold_distance_max: f32,
}

impl ShapeVectorFrameStats {
    pub fn begin_frame(&mut self, total_cells: usize) {
        *self = Self {
            total_cells: total_cells as u32,
            ..Self::default()
        };
    }

    #[inline(always)]
    pub fn note_selection(
        &mut self,
        decision: ShapeVectorDecision,
        resolve_glyph: u8,
        final_glyph: u8,
        fg_rgb: [u8; 3],
        bg_rgb: [u8; 3],
    ) {
        match decision.skip_reason {
            Some(ShapeVectorSkipReason::Clear) => self.clear_skip_cells += 1,
            Some(ShapeVectorSkipReason::Underwater) => self.underwater_skip_cells += 1,
            Some(ShapeVectorSkipReason::DistanceThreshold) => self.threshold_skip_cells += 1,
            None => {}
        }

        if let Some(distance) = decision.distance {
            if decision.skip_reason == Some(ShapeVectorSkipReason::DistanceThreshold) {
                self.threshold_distance_count += 1;
                self.threshold_distance_sum += distance;
                self.threshold_distance_max = self.threshold_distance_max.max(distance);
            } else {
                self.matched_distance_count += 1;
                self.matched_distance_sum += distance;
                self.matched_distance_max = self.matched_distance_max.max(distance);
            }
        }

        if decision.glyph.is_some() {
            self.selector_match_cells += 1;
            if final_glyph != resolve_glyph {
                self.selector_override_cells += 1;
            }
        } else {
            self.resolve_fallback_cells += 1;
            if final_glyph == b' ' {
                self.fallback_space_cells += 1;
            } else {
                self.fallback_structural_cells += 1;
            }
        }

        if final_glyph == b' ' {
            self.final_space_cells += 1;
            if !rgb_is_black(bg_rgb) || fg_rgb != bg_rgb {
                self.colored_space_cells += 1;
            }
        } else {
            self.final_non_space_cells += 1;
        }
    }

    /// Add the cells that `other` counted.
    pub fn add(&mut self, other: &Self) {
        self.semantic_gate_cells += other.semantic_gate_cells;
        self.clear_skip_cells += other.clear_skip_cells;
        self.underwater_skip_cells += other.underwater_skip_cells;
        self.threshold_skip_cells += other.threshold_skip_cells;
        self.selector_match_cells += other.selector_match_cells;
        self.selector_override_cells += other.selector_override_cells;
        self.resolve_fallback_cells += other.resolve_fallback_cells;
        self.fallback_space_cells += other.fallback_space_cells;
        self.fallback_structural_cells += other.fallback_structural_cells;
        self.final_space_cells += other.final_space_cells;
        self.final_non_space_cells += other.final_non_space_cells;
        self.colored_space_cells += other.colored_space_cells;
        self.matched_distance_count += other.matched_distance_count;
        self.threshold_distance_count += other.threshold_distance_count;
        self.matched_distance_sum += other.matched_distance_sum;
        self.threshold_distance_sum += other.threshold_distance_sum;
        self.matched_distance_max = self.matched_distance_max.max(other.matched_distance_max);
        self.threshold_distance_max = self
            .threshold_distance_max
            .max(other.threshold_distance_max);
    }

    pub fn percent_of_total(&self, value: u32) -> f32 {
        if self.total_cells == 0 {
            0.0
        } else {
            value as f32 * 100.0 / self.total_cells as f32
        }
    }

    pub fn avg_matched_distance(&self) -> f32 {
        if self.matched_distance_count == 0 {
            0.0
        } else {
            self.matched_distance_sum / self.matched_distance_count as f32
        }
    }

    pub fn avg_threshold_distance(&self) -> f32 {
        if self.threshold_distance_count == 0 {
            0.0
        } else {
            self.threshold_distance_sum / self.threshold_distance_count as f32
        }
    }
}

fn rgb_is_black(rgb: [u8; 3]) -> bool {
    rgb == [0, 0, 0]
}

/// Glyphs compared at once by [`ShapeVectorMatcher`].
const MATCH_LANES: usize = 8;

/// Finds the glyph whose shape vector is nearest to a cell's.
///
/// An alphabet has at most 95 glyphs, so comparing with all of them in SIMD-sized
/// blocks beats a tree search or a cache, and the result depends on the vector only.
#[derive(Resource)]
pub struct ShapeVectorMatcher {
    active_alphabet: ShapeVectorAlphabetId,
    glyphs: Vec<u8>,
    /// `[block][axis][lane]`; unused lanes are infinitely far away.
    blocks: Vec<[[f32; MATCH_LANES]; 6]>,
}

impl ShapeVectorMatcher {
    pub fn new_default() -> Self {
        Self::new(ShapeVectorAlphabetId::Default, &default_alphabet().entries)
    }

    pub fn new(active_alphabet: ShapeVectorAlphabetId, characters: &[CharacterEntry]) -> Self {
        assert!(!characters.is_empty(), "alphabet has no glyphs");
        let blocks = characters
            .chunks(MATCH_LANES)
            .map(|entries| {
                std::array::from_fn(|axis| {
                    std::array::from_fn(|lane| {
                        entries
                            .get(lane)
                            .map_or(f32::INFINITY, |entry| entry.vector[axis])
                    })
                })
            })
            .collect();
        Self {
            active_alphabet,
            glyphs: characters.iter().map(|entry| entry.glyph).collect(),
            blocks,
        }
    }

    /// The nearest glyph and its squared distance. The first glyph wins ties.
    #[inline(always)]
    pub fn find_glyph_with_distance(&self, vector: [f32; 6]) -> (u8, f32) {
        // The nearest glyph of every lane, then of all of them.
        let mut nearest = [f32::INFINITY; MATCH_LANES];
        let mut nearest_block = [0u32; MATCH_LANES];
        for (block_index, block) in self.blocks.iter().enumerate() {
            let mut distances = [0.0f32; MATCH_LANES];
            for (components, value) in block.iter().zip(vector) {
                for (distance, component) in distances.iter_mut().zip(components) {
                    let difference = component - value;
                    *distance += difference * difference;
                }
            }
            for lane in 0..MATCH_LANES {
                let is_nearer = distances[lane] < nearest[lane];
                nearest[lane] = if is_nearer {
                    distances[lane]
                } else {
                    nearest[lane]
                };
                nearest_block[lane] = if is_nearer {
                    block_index as u32
                } else {
                    nearest_block[lane]
                };
            }
        }
        let mut best = (0, f32::INFINITY);
        for lane in 0..MATCH_LANES {
            let index = nearest_block[lane] as usize * MATCH_LANES + lane;
            if nearest[lane] < best.1 || (nearest[lane] == best.1 && index < best.0) {
                best = (index, nearest[lane]);
            }
        }
        (self.glyphs[best.0], best.1)
    }

    pub fn find_glyph(&self, vector: [f32; 6]) -> u8 {
        self.find_glyph_with_distance(vector).0
    }

    pub fn active_alphabet(&self) -> ShapeVectorAlphabetId {
        self.active_alphabet
    }

    pub fn rebuild_from_alphabet(
        &mut self,
        active_alphabet: ShapeVectorAlphabetId,
        alphabet: &ShapeVectorAlphabetData,
    ) {
        *self = Self::new(active_alphabet, &alphabet.entries);
    }
}

pub fn shape_vector_tuning_input_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut config: ResMut<ShapeVectorConfig>,
) {
    let mut changed = false;

    if keys.just_pressed(KeyCode::BracketLeft) {
        config.distance_threshold = (config.distance_threshold - 0.005).max(0.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        config.distance_threshold = (config.distance_threshold + 0.005).min(1.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Semicolon) {
        config.global_crunch_exponent = (config.global_crunch_exponent - 0.25).max(0.25);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Quote) {
        config.global_crunch_exponent = (config.global_crunch_exponent + 0.25).min(16.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Comma) {
        config.directional_crunch_exponent = (config.directional_crunch_exponent - 0.5).max(0.5);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Period) {
        config.directional_crunch_exponent = (config.directional_crunch_exponent + 0.5).min(20.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Minus) {
        config.sampling_quality = config.sampling_quality.saturating_sub(1).max(1);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Equal) {
        config.sampling_quality = (config.sampling_quality + 1).min(32);
        changed = true;
    }
    if keys.just_pressed(KeyCode::F7) {
        config.enable_global_crunch = !config.enable_global_crunch;
        changed = true;
    }
    if keys.just_pressed(KeyCode::F8) {
        config.enable_directional_crunch = !config.enable_directional_crunch;
        changed = true;
    }
    if keys.just_pressed(KeyCode::F6) {
        config.alphabet = config.alphabet.next();
        changed = true;
    }
    if keys.just_pressed(KeyCode::F12) {
        config.mode = config.mode.next();
        changed = true;
    }
    if keys.just_pressed(KeyCode::Digit9) {
        config.structural_fallback_distance_threshold =
            (config.structural_fallback_distance_threshold - 0.01).max(0.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Digit7) {
        config.contrast_adaptive_threshold_boost =
            (config.contrast_adaptive_threshold_boost - 0.05).max(0.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Digit8) {
        config.contrast_adaptive_threshold_boost =
            (config.contrast_adaptive_threshold_boost + 0.05).min(4.0);
        changed = true;
    }
    if keys.just_pressed(KeyCode::Digit0) {
        config.structural_fallback_distance_threshold =
            (config.structural_fallback_distance_threshold + 0.01).min(2.5);
        changed = true;
    }
    if keys.just_pressed(KeyCode::F10) {
        config.enable_structural_fallback = !config.enable_structural_fallback;
        changed = true;
    }
    if keys.just_pressed(KeyCode::F11) {
        config.enable_contrast_adaptive_threshold = !config.enable_contrast_adaptive_threshold;
        changed = true;
    }
    if keys.just_pressed(KeyCode::Backslash) {
        *config = ShapeVectorConfig::default();
        changed = true;
    }

    if changed {
        info!(
            "Shape-vector tuning: mode={} alphabet={} threshold={:.3} adaptive={} boost={:.2} fallback={:.3} contrast={} global={:.2} directional={:.2} quality={} global_on={} directional_on={} structural_fb={} | keys: F12 mode F6 alphabet [] threshold 7/8 adaptive-boost 9/0 fallback ;' global ,./ directional -= quality F7/F8 toggles F10 structural F11 adaptive \\ reset",
            config.mode.as_str(),
            config.alphabet.as_str(),
            config.distance_threshold,
            config.enable_contrast_adaptive_threshold,
            config.contrast_adaptive_threshold_boost,
            config.structural_fallback_distance_threshold,
            config.structural_fallback_contrast_threshold,
            config.global_crunch_exponent,
            config.directional_crunch_exponent,
            config.sampling_quality,
            config.enable_global_crunch,
            config.enable_directional_crunch,
            config.enable_structural_fallback,
        );
    }
}

fn sample_to_lightness(
    sample: &crate::render::sample_buffer::Sample,
    materials: &[Material],
) -> f32 {
    if sample.spare & spare_bits::MESH_FLAG != 0 {
        let value = |shift: u32| sample.visual >> shift & 0x1F;
        let [r, g, b] =
            [0, 1, 2].map(|i| channel_lightness(i, value(5 * i as u32), sample.diffuse));
        (r + g + b) / 255.0
    } else {
        let mat_idx = (sample.visual & 0x00FF) as usize;
        let Some(material) = materials.get(mat_idx) else {
            return 0.0;
        };
        let mat_cell = material.lookup(0, sample.diffuse);
        let r = mat_cell.bg[0] as f32;
        let g = mat_cell.bg[1] as f32;
        let b = mat_cell.bg[2] as f32;
        (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
    }
}

#[inline(always)]
pub fn sample_to_rgb(
    sample: &crate::render::sample_buffer::Sample,
    materials: &[Material],
) -> [f32; 3] {
    let diffuse_divisor = if (sample.spare & spare_bits::PARITY_MASK) == spare_bits::REFLECTION
        && !sample.is_mesh()
    {
        400.0
    } else {
        255.0
    };

    if sample.spare & spare_bits::MESH_FLAG != 0 {
        let (r8, g8, b8) = rgb555_to_rgb888(sample.visual);
        let diffuse_scale = sample.diffuse as f32 / diffuse_divisor;
        return [
            r8 as f32 * diffuse_scale,
            g8 as f32 * diffuse_scale,
            b8 as f32 * diffuse_scale,
        ];
    }

    let mat_idx = (sample.visual & 0x00FF) as usize;
    let Some(material) = materials.get(mat_idx) else {
        return [0.0, 0.0, 0.0];
    };
    let mat_cell = material.lookup(0, sample.diffuse);
    [
        mat_cell.bg[0] as f32,
        mat_cell.bg[1] as f32,
        mat_cell.bg[2] as f32,
    ]
}

/// [`sample_to_lightness`] of every possible sample.
#[derive(Default)]
pub struct LightnessTable {
    /// Terrain, as `[material][light level]`.
    materials: Vec<[f32; 16]>,
    /// Meshes, as `[diffuse][channel][value]`: what a color channel adds.
    channels: Vec<[[f32; 32]; 3]>,
}

impl LightnessTable {
    pub fn new(materials: &[Material]) -> Self {
        let sample = |visual: usize, diffuse: usize, spare| Sample {
            visual: visual as u16,
            diffuse: diffuse as u8,
            spare,
            height: 0.0,
        };
        Self {
            materials: (0..256)
                .map(|i| {
                    std::array::from_fn(|level| {
                        sample_to_lightness(&sample(i, 17 * level, 0), materials)
                    })
                })
                .collect(),
            channels: (0..256)
                .map(|diffuse| {
                    std::array::from_fn(|channel| {
                        std::array::from_fn(|value| {
                            channel_lightness(channel, value as u16, diffuse as u8)
                        })
                    })
                })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    #[inline(always)]
    fn get(&self, sample: &Sample) -> f32 {
        if sample.is_mesh() {
            let [r, g, b] = &self.channels[sample.diffuse as usize];
            let value = |shift: u32| (sample.visual >> shift & 0x1F) as usize;
            (r[value(0)] + g[value(5)] + b[value(10)]) / 255.0
        } else {
            self.materials[(sample.visual & 0x00FF) as usize][sample.diffuse as usize / 17]
        }
    }
}

/// What one color channel of a mesh sample adds to its lightness, in 0-255.
fn channel_lightness(channel: usize, value: u16, diffuse: u8) -> f32 {
    let weight = [0.2126, 0.7152, 0.0722][channel];
    let diffuse_scale = diffuse as f32 / 255.0;
    weight * ((value as f32 * 255.0 / 31.0) * diffuse_scale)
}

fn glyph_ink(pixel: image::Rgba<u8>) -> f32 {
    let r = pixel[0] as f32 / 255.0;
    let g = pixel[1] as f32 / 255.0;
    let b = pixel[2] as f32 / 255.0;
    let a = pixel[3] as f32 / 255.0;
    let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if a > 0.0 { lum * a } else { lum }
}

/// Least-squares system for the two colors of one glyph.
///
/// Font pixels are bilinear taps at fixed positions inside a cell, so everything
/// except the texel colors is known in advance.
struct GlyphColorFit {
    ink_ink: f32,
    ink_paper: f32,
    paper_paper: f32,
    /// `[y][x]`: ink and paper weights of the 3x3 texels from the cell's first sample.
    texels: [[[f32; 2]; 3]; 3],
}

impl GlyphColorFit {
    fn new(ink_at: impl Fn(u32, u32) -> f32) -> Self {
        let mut fit = Self {
            ink_ink: 0.0,
            ink_paper: 0.0,
            paper_paper: 0.0,
            texels: [[[0.0; 2]; 3]; 3],
        };
        for gy in 0..RUNTIME_FONT_CHAR_HEIGHT {
            for gx in 0..RUNTIME_FONT_CHAR_WIDTH {
                let ink = ink_at(gx, gy);
                let paper = 1.0 - ink;
                fit.ink_ink += ink * ink;
                fit.ink_paper += ink * paper;
                fit.paper_paper += paper * paper;

                let x = (gx as f32 + 0.5) / RUNTIME_FONT_CHAR_WIDTH as f32 * 2.0;
                let y = (gy as f32 + 0.5) / RUNTIME_FONT_CHAR_HEIGHT as f32 * 2.0;
                let (fx, fy) = (x.fract(), y.fract());
                for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
                    for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                        let texel = &mut fit.texels[y as usize + dy][x as usize + dx];
                        texel[0] += ink * wx * wy;
                        texel[1] += paper * wx * wy;
                    }
                }
            }
        }
        fit
    }
}

/// [`GlyphColorFit`] of every glyph in the runtime font.
fn glyph_color_fits() -> &'static [GlyphColorFit] {
    static FITS: OnceLock<Vec<GlyphColorFit>> = OnceLock::new();
    FITS.get_or_init(|| {
        let image = runtime_font_image();
        (0..256u32)
            .map(|glyph| {
                let glyph_x = (glyph % 16) * RUNTIME_FONT_CHAR_WIDTH;
                let glyph_y = (glyph / 16) * RUNTIME_FONT_CHAR_HEIGHT;
                GlyphColorFit::new(|gx, gy| {
                    glyph_ink(*image.get_pixel(glyph_x + gx, glyph_y + gy)).clamp(0.0, 1.0)
                })
            })
            .collect()
    })
}

/// Foreground and background that make `glyph` look most like the cell's samples.
#[inline(always)]
pub fn optimize_glyph_colors(
    buffer: &SampleBuffer,
    materials: &[Material],
    cell_x: usize,
    cell_y: usize,
    glyph: u8,
) -> Option<([u8; 3], [u8; 3])> {
    if glyph == b' ' {
        return None;
    }
    let fit = &glyph_color_fits()[glyph as usize];
    let det = fit.ink_ink * fit.paper_paper - fit.ink_paper * fit.ink_paper;
    if det.abs() < 1e-6 {
        return None;
    }

    let mut ink = [0.0f32; 3];
    let mut paper = [0.0f32; 3];
    let stride = buffer.width as usize;
    let corner = (2 + 2 * cell_y) * stride + 2 + 2 * cell_x;
    for (row, weights) in fit.texels.iter().enumerate() {
        let samples = &buffer.samples[corner + row * stride..][..3];
        for (sample, [ink_weight, paper_weight]) in samples.iter().zip(weights) {
            let color = sample_to_rgb(sample, materials);
            for channel in 0..3 {
                ink[channel] += ink_weight * color[channel];
                paper[channel] += paper_weight * color[channel];
            }
        }
    }

    let to_u8 = |value: f32| (value / det).clamp(0.0, 255.0).round() as u8;
    let solve_ink = |i: usize| ink[i] * fit.paper_paper - paper[i] * fit.ink_paper;
    let solve_paper = |i: usize| fit.ink_ink * paper[i] - fit.ink_paper * ink[i];
    Some((
        std::array::from_fn(|i| to_u8(solve_ink(i))),
        std::array::from_fn(|i| to_u8(solve_paper(i))),
    ))
}

/// Golden-angle spiral offsets of the taps inside one sampling circle.
fn circle_taps(circle_radius: f32, quality: usize) -> Vec<[f32; 2]> {
    let quality = quality.max(1);
    if quality == 1 {
        return vec![[0.0, 0.0]];
    }
    let radius = circle_radius * 2.0;
    (0..quality)
        .map(|i| {
            let radial = (((i as f32) + 0.5) / quality as f32).sqrt() * radius;
            let angle = GOLDEN_ANGLE * i as f32;
            [radial * angle.cos(), radial * angle.sin()]
        })
        .collect()
}

/// Averages lightness inside sampling circles.
///
/// Cells are two samples apart, so a tap hits the same bilinear position in every
/// cell. All taps of a circle therefore add up to one small kernel of texel weights.
struct CircleSampler {
    kernels: Vec<Vec<KernelTexel>>,
    /// First sample row and column that a kernel reads, from the first sample of a cell.
    first: [i32; 2],
    /// Sample rows that the kernels read for one row of cells.
    rows: usize,
    /// Values in half a row of [`LightnessRows`].
    half: usize,
}

/// Weight of the texel at `(dx, dy)` from a cell's first sample.
struct KernelTexel {
    dx: i32,
    dy: i32,
    weight: f32,
    /// Where [`LightnessRows`] has it for the first cell of a row.
    index: usize,
}

/// Lightness around a band of cell rows, as [`CircleSampler`] reads it.
///
/// Each row of samples is split by parity, so that one texel of neighboring cells is contiguous.
#[derive(Default)]
pub struct LightnessRows {
    first_cell_row: usize,
    values: Vec<f32>,
}

impl CircleSampler {
    fn new(points: &[SamplingPoint], taps: &[[f32; 2]], columns: usize) -> Self {
        let mut kernels: Vec<_> = points
            .iter()
            .map(|point| circle_kernel(point, taps))
            .collect();
        let bounds = |axis: fn(&KernelTexel) -> i32| {
            let values = kernels.iter().flatten().map(axis);
            values.fold((0, 0), |(lo, hi), v| (lo.min(v), hi.max(v)))
        };
        let (left, right) = bounds(|texel| texel.dx);
        let (bottom, top) = bounds(|texel| texel.dy);
        let half = columns.next_multiple_of(LANES) + (right - left) as usize / 2 + 1;
        for texel in kernels.iter_mut().flatten() {
            let (x, y) = ((texel.dx - left) as usize, (texel.dy - bottom) as usize);
            texel.index = (2 * y + x % 2) * half + x / 2;
        }
        Self {
            kernels,
            first: [bottom, left],
            rows: (top - bottom) as usize + 1,
            half,
        }
    }

    /// Look up the lightness around the cell rows `cell_rows`. Past the edge of the buffer it
    /// continues with the last sample.
    #[inline(always)]
    fn load(
        &self,
        buffer: &SampleBuffer,
        table: &LightnessTable,
        cell_rows: std::ops::Range<usize>,
        out: &mut LightnessRows,
    ) {
        let [bottom, left] = self.first;
        let rows = 2 * (cell_rows.len() - 1) + self.rows;
        out.first_cell_row = cell_rows.start;
        out.values.resize(rows * 2 * self.half, 0.0);
        let width = buffer.width as usize;
        let last = [buffer.height as i32 - 1, width as i32 - 1];
        for (row, values) in out.values.chunks_exact_mut(2 * self.half).enumerate() {
            let y = (2 + 2 * cell_rows.start as i32 + bottom + row as i32).clamp(0, last[0]);
            let samples = &buffer.samples[y as usize * width..][..width];
            let (even, odd) = values.split_at_mut(self.half);
            for (i, (even, odd)) in even.iter_mut().zip(odd).enumerate() {
                let x = 2 + left + 2 * i as i32;
                *even = table.get(&samples[x.clamp(0, last[1]) as usize]);
                *odd = table.get(&samples[(x + 1).clamp(0, last[1]) as usize]);
            }
        }
    }

    /// Averages of the circles `points` for the cells from `cell_x` on.
    #[inline(always)]
    fn sample<const N: usize>(
        &self,
        rows: &LightnessRows,
        points: std::ops::Range<usize>,
        [cell_x, cell_y]: [usize; 2],
    ) -> [Lanes; N] {
        let origin = (cell_y - rows.first_cell_row) * 4 * self.half + cell_x;
        let values = &rows.values[origin..];
        let mut averages = [[0.0; LANES]; N];
        for (kernel, average) in self.kernels[points].iter().zip(&mut averages) {
            let mut total = [0.0; LANES];
            for texel in kernel {
                let values: &Lanes = values[texel.index..].first_chunk().unwrap();
                total = std::array::from_fn(|i| total[i] + texel.weight * values[i]);
            }
            *average = total.map(|total| total.min(1.0));
        }
        averages
    }
}

/// Sum of the bilinear weights of all taps around `point`, divided by their number.
fn circle_kernel(point: &SamplingPoint, taps: &[[f32; 2]]) -> Vec<KernelTexel> {
    let mut weights = BTreeMap::new();
    for [tap_x, tap_y] in taps {
        let (x, y) = (point.x * 2.0 + tap_x, point.y * 2.0 + tap_y);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
            for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                let texel = (y.floor() as i32 + dy, x.floor() as i32 + dx);
                *weights.entry(texel).or_insert(0.0) += wx * wy / taps.len() as f32;
            }
        }
    }
    weights
        .into_iter()
        .map(|((dy, dx), weight)| KernelTexel {
            dx,
            dy,
            weight,
            index: 0,
        })
        .collect()
}

/// Most external circles that an alphabet can have.
const MAX_EXTERNAL: usize = 10;

/// Picks glyphs from sampled cell shapes. Pure and `Sync`, so rows can run in parallel.
pub struct ShapeVectorAnalyzer<'a> {
    buffer: &'a SampleBuffer,
    alphabet: &'a ShapeVectorAlphabetData,
    config: &'a ShapeVectorConfig,
    matcher: &'a ShapeVectorMatcher,
    water_z: f32,
    /// Samples the 6 internal points, then the external ones if they are in use.
    sampler: CircleSampler,
}

impl<'a> ShapeVectorAnalyzer<'a> {
    pub fn new(
        buffer: &'a SampleBuffer,
        alphabet: &'a ShapeVectorAlphabetData,
        config: &'a ShapeVectorConfig,
        matcher: &'a ShapeVectorMatcher,
        water_z: f32,
    ) -> Self {
        assert!(alphabet.external_points.len() <= MAX_EXTERNAL);
        let mut points = alphabet.sampling_points.to_vec();
        if config.enable_directional_crunch {
            points.extend(&alphabet.external_points);
        }
        Self {
            buffer,
            alphabet,
            config,
            matcher,
            water_z,
            sampler: CircleSampler::new(
                &points,
                &circle_taps(alphabet.circle_radius, config.sampling_quality),
                (buffer.width as usize - 4) / 2,
            ),
        }
    }

    /// Prepare `out` for analyzing `cell_rows`.
    #[inline(always)]
    pub fn load(
        &self,
        table: &LightnessTable,
        cell_rows: std::ops::Range<usize>,
        out: &mut LightnessRows,
    ) {
        self.sampler.load(self.buffer, table, cell_rows, out);
    }

    /// Analyze cell row `cell_y` into `out`, leaving cells where `skip(x)` untouched.
    #[inline(always)]
    pub fn analyze_row(
        &self,
        lightness: &LightnessRows,
        cell_y: usize,
        out: &mut [ShapeVectorDecision],
        skip: impl Fn(usize) -> bool,
    ) {
        let stride = self.buffer.width as usize;
        let samples = &self.buffer.samples[(2 + 2 * cell_y) * stride..][..2 * stride];
        let (lower, upper) = samples.split_at(stride);
        for (block, out) in out.chunks_mut(LANES).enumerate() {
            let first = block * LANES;
            let mut is_sampled = [false; LANES];
            for (i, out) in out.iter_mut().enumerate() {
                let (cell_x, sx) = (first + i, 2 + 2 * (first + i));
                if skip(cell_x) {
                    continue;
                }
                let heights = [lower[sx], lower[sx + 1], upper[sx], upper[sx + 1]];
                match self.skip_reason(heights.map(|sample| sample.height)) {
                    Some(reason) => *out = ShapeVectorDecision::skipped(reason, None),
                    None => is_sampled[i] = true,
                }
            }
            if is_sampled == [false; LANES] {
                continue;
            }
            let vectors = self.shape_vectors(lightness, [first, cell_y]);
            let mut previous = [f32::NAN; 6];
            let mut decision = ShapeVectorDecision::default();
            for (i, out) in out.iter_mut().enumerate() {
                if is_sampled[i] {
                    let vector = vectors.map(|component| component[i]);
                    if vector != previous {
                        (previous, decision) = (vector, self.match_vector(vector));
                    }
                    *out = decision;
                }
            }
        }
    }

    #[inline(always)]
    fn skip_reason(&self, heights: [f32; 4]) -> Option<ShapeVectorSkipReason> {
        if heights.iter().all(|&height| height <= Sample::CLEAR_HEIGHT) {
            return Some(ShapeVectorSkipReason::Clear);
        }
        let is_underwater =
            self.water_z > f32::NEG_INFINITY && heights.iter().all(|&height| height < self.water_z);
        is_underwater.then_some(ShapeVectorSkipReason::Underwater)
    }

    /// The shapes of the cells from `[cell_x, cell_y]` on.
    #[inline(always)]
    fn shape_vectors(&self, lightness: &LightnessRows, at: [usize; 2]) -> [Lanes; 6] {
        let mut vectors: [Lanes; 6] = self.sampler.sample(lightness, 0..6, at);
        let externals = self.sampler.kernels.len() - 6;
        if externals > 0 {
            let external: [Lanes; MAX_EXTERNAL] =
                self.sampler.sample(lightness, 6..6 + externals, at);
            directional_crunch_vectors(
                &mut vectors,
                &external[..externals],
                &self.alphabet.affects_mapping,
                self.config.directional_crunch_exponent,
            );
        }
        if self.config.enable_global_crunch {
            crunch_vectors(&mut vectors, self.config.global_crunch_exponent);
        }
        vectors
    }

    #[inline(always)]
    fn match_vector(&self, vector: [f32; 6]) -> ShapeVectorDecision {
        let effective_threshold = effective_distance_threshold(
            self.config.distance_threshold,
            vector_contrast(&vector),
            self.config.contrast_adaptive_threshold_boost,
            self.config.enable_contrast_adaptive_threshold,
        );
        let (glyph, distance) = self.matcher.find_glyph_with_distance(vector);
        if distance > effective_threshold {
            return ShapeVectorDecision::threshold_rejected(glyph, distance);
        }
        ShapeVectorDecision::accepted(glyph, distance)
    }
}

#[cfg(test)]
mod tests {
    /// One axis of a clamped bilinear tap: the two texels it blends and the fraction.
    struct AxisTap {
        lo: u32,
        hi: u32,
        fraction: f32,
    }

    impl AxisTap {
        fn new(position: f32, size: u32) -> Self {
            let position = position.clamp(0.0, (size - 1) as f32);
            let lo = position as u32;
            Self {
                lo,
                hi: (lo + 1).min(size - 1),
                fraction: position - lo as f32,
            }
        }
    }

    use super::*;
    use crate::render::material::test_materials;
    use crate::render::sample_buffer::{Sample, spare_bits as sb};

    #[test]
    fn test_default_alphabet_metadata_loaded() {
        let alphabet = default_alphabet();
        assert_eq!(alphabet.entries.len(), 95);
        assert_eq!(alphabet.sampling_points.len(), 6);
        assert_eq!(alphabet.external_points.len(), 10);
        assert_eq!(alphabet.affects_mapping.len(), 6);
        assert!((alphabet.circle_radius - 0.28125).abs() < 1e-6);
    }

    #[test]
    fn test_effective_distance_threshold_uses_contrast_boost() {
        let threshold = effective_distance_threshold(0.08, 0.8, 0.25, true);
        assert!((threshold - 0.28).abs() < 1e-6);
    }

    #[test]
    fn test_effective_distance_threshold_can_be_disabled() {
        let threshold = effective_distance_threshold(0.08, 0.8, 0.25, false);
        assert!((threshold - 0.08).abs() < 1e-6);
    }

    #[test]
    fn test_find_glyph_returns_valid_cp437() {
        let matcher = ShapeVectorMatcher::new_default();
        let glyph = matcher.find_glyph([0.1, 0.1, 0.3, 0.3, 0.05, 0.05]);
        assert!((0x20..=0x7E).contains(&glyph));
    }

    #[test]
    fn matcher_finds_the_nearest_glyph_of_the_whole_alphabet() {
        let entries = &default_alphabet().entries;
        // 95 glyphs do not fill the last block, so its padding is covered too.
        assert_ne!(entries.len() % MATCH_LANES, 0);
        let matcher = ShapeVectorMatcher::new_default();
        let squared = |a: &[f32; 6], b: &[f32; 6]| -> f32 {
            a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
        };
        for i in 0..4096u32 {
            let vector = std::array::from_fn(|axis| ((i >> (2 * axis)) % 4) as f32 / 3.0);
            let (glyph, distance) = matcher.find_glyph_with_distance(vector);
            let best = entries
                .iter()
                .map(|entry| squared(&entry.vector, &vector))
                .fold(f32::INFINITY, f32::min);
            assert!((distance - best).abs() < 1e-6, "{vector:?}");
            let chosen = entries.iter().find(|entry| entry.glyph == glyph).unwrap();
            assert!((squared(&chosen.vector, &vector) - best).abs() < 1e-6);
        }
    }

    #[test]
    fn color_fit_reproduces_a_cell_drawn_with_the_glyph() {
        let mut buf = SampleBuffer::new(4, 4);
        let materials = test_materials();
        let mesh = |visual| Sample {
            visual,
            diffuse: 255,
            spare: sb::MESH_FLAG,
            height: 50.0,
        };
        // A uniform cell must fit to its own color, whatever the glyph.
        buf.samples.fill(mesh(0b00000_11111_00000));
        for glyph in [b'#', b'/', b'.'] {
            let (fg, bk) = optimize_glyph_colors(&buf, &materials, 1, 1, glyph).unwrap();
            assert_eq!((fg, bk), ([0, 255, 0], [0, 255, 0]), "{}", glyph as char);
        }
        // '_' has its ink at the end of the cell: that is where the bright row goes.
        for x in 0..buf.width {
            *buf.sample_at_mut(x, 6) = mesh(0b11111_00000_00000);
        }
        let (fg, bk) = optimize_glyph_colors(&buf, &materials, 1, 1, b'_').unwrap();
        assert!(fg[2] > bk[2] && fg[1] < bk[1], "fg {fg:?}, bk {bk:?}");
    }

    #[test]
    fn test_find_glyph_with_distance_returns_zero_for_exact_match() {
        let entries = [CharacterEntry {
            glyph: b'X',
            vector: [0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
        }];
        let matcher = ShapeVectorMatcher::new(ShapeVectorAlphabetId::Default, &entries);
        let (glyph, dist) = matcher.find_glyph_with_distance([0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
        assert_eq!(glyph, b'X');
        assert!(dist < 1e-10);
    }

    #[test]
    fn test_sample_to_lightness_range() {
        let materials = test_materials();
        let sample = Sample {
            visual: 31,
            diffuse: 255,
            spare: sb::MESH_FLAG,
            height: 10.0,
        };
        let l = sample_to_lightness(&sample, &materials);
        assert!((l - 0.2126).abs() < 0.01);
    }

    #[test]
    fn fast_powf_matches_powf() {
        for exponent in [0.0, 0.5, 1.0, 2.5, 3.3, 6.0, 7.0, 12.5, 40.0] {
            for i in 0..=100 {
                let x = i as f32 / 100.0;
                let (fast, exact) = (fast_powf([x; LANES], exponent)[0], x.powf(exponent));
                assert!(
                    (fast - exact).abs() < 1e-6,
                    "{x}^{exponent}: {fast} != {exact}"
                );
            }
        }
    }

    #[test]
    fn test_crunch_vector_preserves_max() {
        let mut v = [0.1, 0.3, 0.2, 0.4, 0.15, 0.05].map(|v| [v; LANES]);
        v[3][1] = 0.0; // the lanes do not mix
        crunch_vectors(&mut v, 3.0);
        let max = |lane: usize| v.iter().map(|v| v[lane]).fold(0.0f32, f32::max);
        assert!((max(0) - 0.4).abs() < 1e-6);
        assert!((max(1) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn black_cells_stay_black() {
        let mut v = [[0.0; LANES]; 6];
        directional_crunch_vectors(&mut v, &[], &default_alphabet().affects_mapping, 6.0);
        crunch_vectors(&mut v, 2.5);
        assert_eq!(v, [[0.0; LANES]; 6]);
    }

    #[test]
    fn test_directional_crunch_uses_external_context() {
        let mut v = [[0.2; LANES]; 6];
        let external = [[0.8; LANES]; 10];
        let mapping = &default_alphabet().affects_mapping;
        directional_crunch_vectors(&mut v, &external, mapping, 7.0);
        assert!(v.iter().flatten().all(|&c| c < 0.2));
    }

    #[test]
    fn the_lightness_table_equals_the_calculation() {
        let materials = test_materials();
        let table = LightnessTable::new(&materials);
        for visual in (0..=u16::MAX).step_by(7) {
            for diffuse in (0..=255).step_by(5) {
                for spare in [0, sb::MESH_FLAG] {
                    let sample = Sample {
                        visual,
                        diffuse,
                        spare,
                        height: 0.0,
                    };
                    assert_eq!(table.get(&sample), sample_to_lightness(&sample, &materials));
                }
            }
        }
    }

    #[test]
    fn circle_kernels_equal_the_average_of_all_taps() {
        let (width, height) = (24u32, 16u32);
        let mut buf = SampleBuffer::new((width - 4) / 2, (height - 4) / 2);
        assert_eq!((buf.width, buf.height), (width, height));
        for (i, sample) in buf.samples.iter_mut().enumerate() {
            *sample = Sample {
                visual: (i * 7919 % 32768) as u16,
                diffuse: (i * 31 % 256) as u8,
                spare: sb::MESH_FLAG,
                height: 50.0,
            };
        }
        let (table, mut rows) = (
            LightnessTable::new(&test_materials()),
            LightnessRows::default(),
        );
        let alphabet = default_alphabet();
        let mut points = alphabet.sampling_points.to_vec();
        points.extend(&alphabet.external_points);

        for quality in [1, 3, 8, 32] {
            let taps = circle_taps(alphabet.circle_radius, quality);
            let sampler = CircleSampler::new(&points, &taps, 10);
            // Every cell row, so that taps past each edge are covered.
            sampler.load(&buf, &table, 0..6, &mut rows);
            for (cell_y, cell_x) in (0..6).flat_map(|y| (0..10).map(move |x| (y, x))) {
                let first = cell_x / LANES * LANES;
                let averages: [Lanes; 16] = sampler.sample(&rows, 0..16, [first, cell_y]);
                for (point, average) in points.iter().zip(averages) {
                    let average = average[cell_x - first];
                    let tap_sum: f32 = taps
                        .iter()
                        .map(|[dx, dy]| {
                            let at = |cell: usize, offset: f32| (2 + 2 * cell) as f32 + offset;
                            let x = AxisTap::new(at(cell_x, point.x * 2.0 + dx), width);
                            let y = AxisTap::new(at(cell_y, point.y * 2.0 + dy), height);
                            let texel = |x: u32, y: u32| table.get(buf.sample_at(x, y));
                            let mix = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
                            mix(
                                mix(texel(x.lo, y.lo), texel(x.hi, y.lo), x.fraction),
                                mix(texel(x.lo, y.hi), texel(x.hi, y.hi), x.fraction),
                                y.fraction,
                            )
                        })
                        .sum();
                    let expected = tap_sum / taps.len() as f32;
                    assert!(
                        (average - expected).abs() < 1e-5,
                        "quality {quality}, cell ({cell_x}, {cell_y}): {average} != {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_sample_cell_vector_returns_six_values() {
        let mut buf = SampleBuffer::new(4, 4);
        let materials = test_materials();
        for dy in 0..3u32 {
            for dx in 0..3u32 {
                *buf.sample_at_mut(2 + dx, 2 + dy) = Sample {
                    visual: 31,
                    diffuse: 255,
                    spare: sb::MESH_FLAG,
                    height: 50.0,
                };
            }
        }
        let matcher = ShapeVectorMatcher::new_default();
        let config = ShapeVectorConfig::default();
        let analyzer = ShapeVectorAnalyzer::new(&buf, default_alphabet(), &config, &matcher, 0.0);
        let mut rows = LightnessRows::default();
        analyzer.load(&LightnessTable::new(&materials), 0..4, &mut rows);
        let v = analyzer.shape_vectors(&rows, [0, 0]);
        assert!(v.iter().flatten().all(|&c| (0.0..=1.0).contains(&c)));
    }

    fn select_first_cell(
        buf: &SampleBuffer,
        water_z: f32,
        distance_threshold: f32,
    ) -> ShapeVectorDecision {
        let config = ShapeVectorConfig {
            distance_threshold,
            global_crunch_exponent: 3.0,
            directional_crunch_exponent: 7.0,
            enable_contrast_adaptive_threshold: true,
            ..Default::default()
        };
        let matcher = ShapeVectorMatcher::new_default();
        let analyzer =
            ShapeVectorAnalyzer::new(buf, default_alphabet(), &config, &matcher, water_z);
        let mut rows = LightnessRows::default();
        analyzer.load(&LightnessTable::new(&test_materials()), 0..4, &mut rows);
        let mut decisions = [ShapeVectorDecision::resolve_fallback(); 4];
        analyzer.analyze_row(&rows, 0, &mut decisions, |_| false);
        decisions[0]
    }

    #[test]
    fn test_glyph_selector_returns_none_for_clear_cells() {
        let buf = SampleBuffer::new(4, 4);
        let decision = select_first_cell(&buf, f32::NEG_INFINITY, 0.05);
        assert_eq!(decision.glyph, None);
        assert_eq!(decision.skip_reason, Some(ShapeVectorSkipReason::Clear));
    }

    #[test]
    fn test_glyph_selector_returns_some_for_mesh_cells() {
        let mut buf = SampleBuffer::new(4, 4);
        for dy in 0..3u32 {
            for dx in 0..3u32 {
                *buf.sample_at_mut(2 + dx, 2 + dy) = Sample {
                    visual: 31 | (15 << 5) | (10 << 10),
                    diffuse: 200,
                    spare: sb::MESH_FLAG,
                    height: 50.0,
                };
            }
        }

        let decision = select_first_cell(&buf, f32::NEG_INFINITY, 1.0);
        assert!(decision.glyph.is_some());
    }

    #[test]
    fn test_glyph_selector_skips_underwater() {
        let mut buf = SampleBuffer::new(4, 4);
        for dy in 0..3u32 {
            for dx in 0..3u32 {
                *buf.sample_at_mut(2 + dx, 2 + dy) = Sample {
                    visual: 31,
                    diffuse: 200,
                    spare: sb::MESH_FLAG,
                    height: 10.0,
                };
            }
        }

        let decision = select_first_cell(&buf, 50.0, 1.0);
        assert_eq!(decision.glyph, None);
        assert_eq!(
            decision.skip_reason,
            Some(ShapeVectorSkipReason::Underwater)
        );
    }

    #[test]
    fn test_glyph_selector_classifies_threshold_skip() {
        let mut buf = SampleBuffer::new(4, 4);
        for dy in 0..3u32 {
            for dx in 0..3u32 {
                *buf.sample_at_mut(2 + dx, 2 + dy) = Sample {
                    visual: 31 | (15 << 5) | (10 << 10),
                    diffuse: 200,
                    spare: sb::MESH_FLAG,
                    height: 50.0,
                };
            }
        }

        let decision = select_first_cell(&buf, f32::NEG_INFINITY, 0.0);
        assert_eq!(
            decision.skip_reason,
            Some(ShapeVectorSkipReason::DistanceThreshold)
        );
        assert!(decision.distance.is_some());
    }

    #[test]
    fn test_shape_vector_frame_stats_counts_colored_space_fallback() {
        let mut stats = ShapeVectorFrameStats::default();
        stats.begin_frame(1);
        stats.note_selection(
            ShapeVectorDecision::resolve_fallback(),
            b' ',
            b' ',
            [153, 153, 255],
            [102, 102, 204],
        );
        assert_eq!(stats.resolve_fallback_cells, 1);
        assert_eq!(stats.fallback_space_cells, 1);
        assert_eq!(stats.final_space_cells, 1);
        assert_eq!(stats.colored_space_cells, 1);
    }

    #[test]
    fn test_registry_exposes_two_alphabets() {
        let registry = ShapeVectorAlphabetRegistry::default();
        assert_eq!(
            registry.get(ShapeVectorAlphabetId::Default).entries.len(),
            95
        );
        assert!(registry.get(ShapeVectorAlphabetId::Minimal).entries.len() < 95);
        assert!(registry.get(ShapeVectorAlphabetId::Minimal).entries.len() >= 8);
    }

    #[test]
    fn test_matcher_rebuild_switches_alphabet() {
        let registry = ShapeVectorAlphabetRegistry::default();
        let mut matcher = ShapeVectorMatcher::new_default();
        assert_eq!(matcher.active_alphabet(), ShapeVectorAlphabetId::Default);
        matcher.rebuild_from_alphabet(
            ShapeVectorAlphabetId::Minimal,
            registry.get(ShapeVectorAlphabetId::Minimal),
        );
        assert_eq!(matcher.active_alphabet(), ShapeVectorAlphabetId::Minimal);
        let allowed = registry
            .get(ShapeVectorAlphabetId::Minimal)
            .entries
            .iter()
            .map(|entry| entry.glyph)
            .collect::<BTreeSet<_>>();
        let glyph = matcher.find_glyph([0.1, 0.1, 0.3, 0.3, 0.05, 0.05]);
        assert!(allowed.contains(&glyph));
    }
}
