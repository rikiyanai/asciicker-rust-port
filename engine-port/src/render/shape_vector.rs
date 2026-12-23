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
use crate::render::parallel::par_rows2;
use crate::render::quantize::rgb555_to_rgb888;
use crate::render::sample_buffer::{SampleBuffer, spare_bits};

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
    let wanted: BTreeSet<u8> = [b' ', b'.', b':', b'-', b'=', b'+', b'*', b'#', b'%', b'@']
        .into_iter()
        .collect();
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

/// `x.powf(exponent)` for `x >= 0`, much faster if the exponent is a small multiple of 0.5.
#[inline]
fn fast_powf(x: f32, exponent: f32) -> f32 {
    let halves = exponent * 2.0;
    if !(0.0..=64.0).contains(&halves) || halves.fract() != 0.0 {
        return x.powf(exponent);
    }
    let mut halves = halves as u32;
    let mut result = if halves & 1 == 1 { x.sqrt() } else { 1.0 };
    halves >>= 1;
    let mut square = x;
    while halves > 0 {
        if halves & 1 == 1 {
            result *= square;
        }
        square *= square;
        halves >>= 1;
    }
    result
}

fn crunch_vector(v: &mut [f32; 6], exponent: f32) {
    let max = v.iter().copied().fold(0.0f32, f32::max);
    if max <= 1e-6 {
        return;
    }
    for component in v.iter_mut() {
        let normalized = *component / max;
        let enhanced = fast_powf(normalized, exponent);
        *component = enhanced * max;
    }
}

fn directional_crunch_vector(
    vector: &mut [f32; 6],
    external_vector: &[f32],
    affects_mapping: &[Vec<usize>; 6],
    exponent: f32,
) {
    for idx in 0..vector.len() {
        let value = vector[idx];
        let mut context_value = 0.0f32;
        for &external_idx in &affects_mapping[idx] {
            if let Some(&external) = external_vector.get(external_idx) {
                context_value = context_value.max(external);
            }
        }

        if context_value <= value || context_value <= 1e-6 {
            continue;
        }

        let normalized = value / context_value;
        let enhanced = fast_powf(normalized, exponent);
        vector[idx] = enhanced * context_value;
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
    pub fn find_glyph_with_distance(&self, vector: [f32; 6]) -> (u8, f32) {
        let mut nearest = (0, f32::INFINITY);
        for (block_index, block) in self.blocks.iter().enumerate() {
            let mut distances = [0.0f32; MATCH_LANES];
            for (components, value) in block.iter().zip(vector) {
                for (distance, component) in distances.iter_mut().zip(components) {
                    let difference = component - value;
                    *distance += difference * difference;
                }
            }
            for (lane, distance) in distances.into_iter().enumerate() {
                if distance < nearest.1 {
                    nearest = (block_index * MATCH_LANES + lane, distance);
                }
            }
        }
        (self.glyphs[nearest.0], nearest.1)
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

pub fn sample_to_lightness(
    sample: &crate::render::sample_buffer::Sample,
    materials: &[Material],
) -> f32 {
    if sample.spare & spare_bits::MESH_FLAG != 0 {
        let r5 = (sample.visual & 0x1F) as f32;
        let g5 = ((sample.visual >> 5) & 0x1F) as f32;
        let b5 = ((sample.visual >> 10) & 0x1F) as f32;
        let diffuse_scale = sample.diffuse as f32 / 255.0;
        let r = (r5 * 255.0 / 31.0) * diffuse_scale;
        let g = (g5 * 255.0 / 31.0) * diffuse_scale;
        let b = (b5 * 255.0 / 31.0) * diffuse_scale;
        (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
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

/// Per-frame sample colors, computed once so that the many overlapping taps of
/// the shape-vector pass do not redo material lookups.
pub struct FrameSamples {
    width: u32,
    height: u32,
    lightness: Vec<f32>,
    rgb: Vec<[f32; 3]>,
}

impl FrameSamples {
    pub fn new(buffer: &SampleBuffer, materials: &[Material]) -> Self {
        let mut lightness = vec![0.0; buffer.samples.len()];
        let mut rgb = vec![[0.0; 3]; buffer.samples.len()];
        let width = buffer.width as usize;
        par_rows2(&mut lightness, &mut rgb, width, 8, |row, lightness, rgb| {
            let samples = &buffer.samples[row * width..];
            for ((sample, lightness), rgb) in samples.iter().zip(lightness).zip(rgb) {
                *lightness = sample_to_lightness(sample, materials);
                *rgb = sample_to_rgb(sample, materials);
            }
        });
        Self {
            width: buffer.width,
            height: buffer.height,
            lightness,
            rgb,
        }
    }

    fn lightness_row(&self, y: u32) -> &[f32] {
        let width = self.width as usize;
        &self.lightness[y as usize * width..][..width]
    }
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
    /// `[(ink, paper)]` weights of the 3x3 texels from the cell's first sample.
    texels: [[f32; 2]; 9],
}

impl GlyphColorFit {
    fn new(ink_at: impl Fn(u32, u32) -> f32) -> Self {
        let mut fit = Self {
            ink_ink: 0.0,
            ink_paper: 0.0,
            paper_paper: 0.0,
            texels: [[0.0; 2]; 9],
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
                        let texel = &mut fit.texels[(y as usize + dy) * 3 + x as usize + dx];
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
pub fn optimize_glyph_colors(
    frame: &FrameSamples,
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
    let corner = (2 + 2 * cell_y) * frame.width as usize + 2 + 2 * cell_x;
    for (row, weights) in fit.texels.chunks_exact(3).enumerate() {
        let colors = &frame.rgb[corner + row * frame.width as usize..][..3];
        for (color, [ink_weight, paper_weight]) in colors.iter().zip(weights) {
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

/// Averages lightness inside sampling circles for whole cell rows.
///
/// Cells are two samples apart, so a tap hits the same bilinear position in every
/// cell. All taps of a circle therefore add up to one small kernel of texel weights.
struct CircleSampler {
    kernels: Vec<Vec<KernelTexel>>,
    columns: usize,
    /// Furthest kernel column from the cell origin, in samples.
    reach: usize,
}

/// Weight of the texel at `(dx, dy)` from a cell's first sample.
struct KernelTexel {
    dx: i32,
    dy: i32,
    weight: f32,
}

impl CircleSampler {
    fn new(points: &[SamplingPoint], taps: &[[f32; 2]], columns: usize) -> Self {
        let kernels: Vec<_> = points
            .iter()
            .map(|point| circle_kernel(point, taps))
            .collect();
        let reach = kernels
            .iter()
            .flatten()
            .map(|texel| texel.dx.unsigned_abs() as usize)
            .max()
            .unwrap_or(0);
        Self {
            kernels,
            columns,
            reach,
        }
    }

    /// Averages for cell row `cell_y`, laid out as `[point * columns + column]`.
    fn sample_row(&self, frame: &FrameSamples, cell_y: usize) -> Vec<f32> {
        let mut averages = vec![0.0f32; self.kernels.len() * self.columns];
        let mut rows: BTreeMap<i32, [Vec<f32>; 2]> = BTreeMap::new();
        for (kernel, totals) in self
            .kernels
            .iter()
            .zip(averages.chunks_exact_mut(self.columns))
        {
            for texel in kernel {
                let row = rows.entry(texel.dy).or_insert_with(|| {
                    let y = (2 + 2 * cell_y as i32 + texel.dy).clamp(0, frame.height as i32 - 1);
                    self.split_columns(frame.lightness_row(y as u32))
                });
                let start = (texel.dx + self.reach as i32) as usize;
                let values = &row[start % 2][start / 2..][..self.columns];
                for (total, value) in totals.iter_mut().zip(values) {
                    *total += texel.weight * value;
                }
            }
            for total in totals {
                *total = total.min(1.0);
            }
        }
        averages
    }

    /// Split a texel row by parity, so that one texel of every cell is contiguous.
    ///
    /// Element `c` of half `p` is texel `2 + 2 * c + p - reach`, clamped to the row.
    fn split_columns(&self, row: &[f32]) -> [Vec<f32>; 2] {
        let last = row.len() as i32 - 1;
        std::array::from_fn(|parity| {
            (0..self.columns + self.reach + 1)
                .map(|column| {
                    let x = (2 + 2 * column + parity) as i32 - self.reach as i32;
                    row[x.clamp(0, last) as usize]
                })
                .collect()
        })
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
        .map(|((dy, dx), weight)| KernelTexel { dx, dy, weight })
        .collect()
}

pub fn sample_cell_vector(
    buffer: &SampleBuffer,
    materials: &[Material],
    cell_x: usize,
    cell_y: usize,
) -> [f32; 6] {
    let alphabet = default_alphabet();
    let columns = cell_x + 1;
    let row = CircleSampler::new(
        &alphabet.sampling_points,
        &circle_taps(alphabet.circle_radius, DEFAULT_SAMPLING_QUALITY),
        columns,
    )
    .sample_row(&FrameSamples::new(buffer, materials), cell_y);
    std::array::from_fn(|point| row[point * columns + cell_x])
}

/// Picks glyphs from sampled cell shapes. Pure and `Sync`, so rows can run in parallel.
pub struct ShapeVectorAnalyzer<'a> {
    buffer: &'a SampleBuffer,
    frame: &'a FrameSamples,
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
        frame: &'a FrameSamples,
        alphabet: &'a ShapeVectorAlphabetData,
        config: &'a ShapeVectorConfig,
        matcher: &'a ShapeVectorMatcher,
        water_z: f32,
    ) -> Self {
        let mut points = alphabet.sampling_points.to_vec();
        if config.enable_directional_crunch {
            points.extend(&alphabet.external_points);
        }
        Self {
            buffer,
            frame,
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

    /// Analyze cell row `cell_y` into `out`, leaving cells where `skip(x)` untouched.
    pub fn analyze_row(
        &self,
        cell_y: usize,
        out: &mut [ShapeVectorDecision],
        skip: impl Fn(usize) -> bool,
    ) {
        let lightness = self.sampler.sample_row(self.frame, cell_y);
        for (cell_x, out) in out.iter_mut().enumerate() {
            if !skip(cell_x) {
                *out = self.analyze_cell(cell_x, cell_y, &lightness);
            }
        }
    }

    fn analyze_cell(&self, cell_x: usize, cell_y: usize, lightness: &[f32]) -> ShapeVectorDecision {
        let sx = (2 + 2 * cell_x) as u32;
        let sy = (2 + 2 * cell_y) as u32;

        let heights = [
            self.buffer.sample_at(sx, sy).height,
            self.buffer.sample_at(sx + 1, sy).height,
            self.buffer.sample_at(sx, sy + 1).height,
            self.buffer.sample_at(sx + 1, sy + 1).height,
        ];
        if heights
            .iter()
            .all(|&height| height <= crate::render::sample_buffer::Sample::CLEAR_HEIGHT)
        {
            return ShapeVectorDecision::skipped(ShapeVectorSkipReason::Clear, None);
        }

        if self.water_z > f32::NEG_INFINITY
            && heights.iter().copied().fold(f32::NEG_INFINITY, f32::max) < self.water_z
        {
            return ShapeVectorDecision::skipped(ShapeVectorSkipReason::Underwater, None);
        }

        let mut at_cell = lightness.iter().skip(cell_x).step_by(self.sampler.columns);
        let mut vector: [f32; 6] = std::array::from_fn(|_| *at_cell.next().unwrap());

        if self.config.enable_directional_crunch && !self.alphabet.external_points.is_empty() {
            let external: Vec<f32> = at_cell.copied().collect();
            directional_crunch_vector(
                &mut vector,
                &external,
                &self.alphabet.affects_mapping,
                self.config.directional_crunch_exponent,
            );
        }

        if self.config.enable_global_crunch {
            crunch_vector(&mut vector, self.config.global_crunch_exponent);
        }
        self.match_vector(vector)
    }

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
        let frame = FrameSamples::new(&buf, &materials);
        for glyph in [b'#', b'/', b'.'] {
            let (fg, bk) = optimize_glyph_colors(&frame, 1, 1, glyph).unwrap();
            assert_eq!((fg, bk), ([0, 255, 0], [0, 255, 0]), "{}", glyph as char);
        }
        // '_' has its ink at the end of the cell: that is where the bright row goes.
        for x in 0..buf.width {
            *buf.sample_at_mut(x, 6) = mesh(0b11111_00000_00000);
        }
        let frame = FrameSamples::new(&buf, &materials);
        let (fg, bk) = optimize_glyph_colors(&frame, 1, 1, b'_').unwrap();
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
                let (fast, exact) = (fast_powf(x, exponent), x.powf(exponent));
                assert!(
                    (fast - exact).abs() < 1e-6,
                    "{x}^{exponent}: {fast} != {exact}"
                );
            }
        }
    }

    #[test]
    fn test_crunch_vector_preserves_max() {
        let mut v = [0.1, 0.3, 0.2, 0.4, 0.15, 0.05];
        let max_before = v.iter().copied().fold(0.0f32, f32::max);
        crunch_vector(&mut v, 3.0);
        let max_after = v.iter().copied().fold(0.0f32, f32::max);
        assert!((max_before - max_after).abs() < 1e-6);
    }

    #[test]
    fn test_directional_crunch_uses_external_context() {
        let mut v = [0.2, 0.2, 0.2, 0.2, 0.2, 0.2];
        let external = vec![0.8; 10];
        let mapping = default_alphabet().affects_mapping.clone();
        directional_crunch_vector(&mut v, &external, &mapping, 7.0);
        assert!(v.iter().all(|&c| c < 0.2));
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
        let frame = FrameSamples::new(&buf, &test_materials());
        let alphabet = default_alphabet();
        let mut points = alphabet.sampling_points.to_vec();
        points.extend(&alphabet.external_points);

        for quality in [1, 3, 8, 32] {
            let taps = circle_taps(alphabet.circle_radius, quality);
            let sampler = CircleSampler::new(&points, &taps, 10);
            // Every cell row, so that taps past each edge are covered.
            for cell_y in 0..6 {
                let row = sampler.sample_row(&frame, cell_y);
                for (i, average) in row.iter().enumerate() {
                    let (point, cell_x) = (&points[i / 10], i % 10);
                    let tap_sum: f32 = taps
                        .iter()
                        .map(|[dx, dy]| {
                            let at = |cell: usize, offset: f32| (2 + 2 * cell) as f32 + offset;
                            let x = AxisTap::new(at(cell_x, point.x * 2.0 + dx), width);
                            let y = AxisTap::new(at(cell_y, point.y * 2.0 + dy), height);
                            let texel = |x: u32, y: u32| frame.lightness_row(y)[x as usize];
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
        let v = sample_cell_vector(&buf, &materials, 0, 0);
        assert_eq!(v.len(), 6);
        assert!(v.iter().all(|&c| c >= 0.0 && c <= 1.0));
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
        let frame = FrameSamples::new(buf, &test_materials());
        let matcher = ShapeVectorMatcher::new_default();
        let analyzer =
            ShapeVectorAnalyzer::new(buf, &frame, default_alphabet(), &config, &matcher, water_z);
        let mut decisions = [ShapeVectorDecision::resolve_fallback(); 4];
        analyzer.analyze_row(0, &mut decisions, |_| false);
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
