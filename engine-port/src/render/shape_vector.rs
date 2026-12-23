//! Alex Harri shape-vector glyph matching with the upstream default alphabet.
//!
//! This uses the real `default.json` alphabet metadata:
//! - 95 printable ASCII glyph vectors
//! - 6 internal sampling circles
//! - 10 external sampling circles
//! - directional crunch affects-mapping
//!
//! The runtime path stays CPU-side: [`ShapeVectorAnalyzer`] samples cells (pure,
//! parallel), then [`match_cell_shape`] picks glyphs in cell order.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::OnceLock;

use bevy::prelude::*;
use image::{RgbaImage, load_from_memory};
use kiddo::KdTree;
use kiddo::float::distance::SquaredEuclidean;
use lru::LruCache;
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
const RUNTIME_FONT_PIXELS: usize = (RUNTIME_FONT_CHAR_WIDTH * RUNTIME_FONT_CHAR_HEIGHT) as usize;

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

fn quantize_to_key(v: &[f32; 6]) -> u32 {
    let mut key: u32 = 0;
    for &component in v {
        let q = ((component * 32.0).floor() as u32).min(31);
        key = (key << 5) | q;
    }
    key
}

fn crunch_vector(v: &mut [f32; 6], exponent: f32) {
    let max = v.iter().copied().fold(0.0f32, f32::max);
    if max <= 1e-6 {
        return;
    }
    for component in v.iter_mut() {
        let normalized = *component / max;
        let enhanced = normalized.powf(exponent);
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
        let enhanced = normalized.powf(exponent);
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

#[derive(Resource)]
pub struct ShapeVectorMatcher {
    active_alphabet: ShapeVectorAlphabetId,
    tree: KdTree<f32, 6>,
    cache: LruCache<u32, (u8, f32)>,
    entries: Vec<CharacterEntry>,
    cache_hits: u64,
    cache_misses: u64,
}

impl ShapeVectorMatcher {
    pub fn new_default() -> Self {
        Self::new(ShapeVectorAlphabetId::Default, &default_alphabet().entries)
    }

    pub fn new(active_alphabet: ShapeVectorAlphabetId, characters: &[CharacterEntry]) -> Self {
        let mut tree = KdTree::<f32, 6>::new();
        for (idx, entry) in characters.iter().enumerate() {
            tree.add(&entry.vector, idx as u64);
        }

        Self {
            active_alphabet,
            tree,
            cache: LruCache::new(NonZeroUsize::new(8192).unwrap()),
            entries: characters.to_vec(),
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    pub fn find_glyph_with_distance(&mut self, vector: [f32; 6]) -> (u8, f32) {
        let key = quantize_to_key(&vector);
        if let Some(&(glyph, distance)) = self.cache.get(&key) {
            self.cache_hits += 1;
            return (glyph, distance);
        }

        self.cache_misses += 1;
        let nearest = self.tree.nearest_one::<SquaredEuclidean>(&vector);
        let glyph = self.entries[nearest.item as usize].glyph;
        let distance = nearest.distance;
        self.cache.put(key, (glyph, distance));
        (glyph, distance)
    }

    pub fn find_glyph(&mut self, vector: [f32; 6]) -> u8 {
        self.find_glyph_with_distance(vector).0
    }

    pub fn cache_hit_rate(&self) -> f64 {
        let total = self.cache_hits + self.cache_misses;
        if total == 0 {
            0.0
        } else {
            self.cache_hits as f64 / total as f64
        }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.cache_hits = 0;
        self.cache_misses = 0;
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

    fn bilinear_rgb(&self, px: f32, py: f32) -> [f32; 3] {
        let x = AxisTap::new(px, self.width);
        let y = AxisTap::new(py, self.height);
        let (fx, fy) = (x.fraction, y.fraction);
        let at = |x: u32, y: u32| self.rgb[(y * self.width + x) as usize];
        let lerp = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
            [
                a[0] * (1.0 - t) + b[0] * t,
                a[1] * (1.0 - t) + b[1] * t,
                a[2] * (1.0 - t) + b[2] * t,
            ]
        };
        let top = lerp(at(x.lo, y.lo), at(x.hi, y.lo), fx);
        let bottom = lerp(at(x.lo, y.hi), at(x.hi, y.hi), fx);
        lerp(top, bottom, fy)
    }

    fn lightness_row(&self, y: u32) -> &[f32] {
        let width = self.width as usize;
        &self.lightness[y as usize * width..][..width]
    }
}

/// One axis of a bilinear tap: the two texels it blends and the blend fraction.
#[derive(Debug, Clone, Copy)]
struct AxisTap {
    lo: u32,
    hi: u32,
    fraction: f32,
}

impl AxisTap {
    fn new(position: f32, size: u32) -> Self {
        let position = position.clamp(0.0, (size - 1) as f32);
        // Truncation equals floor: the position is non-negative.
        let lo = position as u32;
        Self {
            lo,
            hi: (lo + 1).min(size - 1),
            fraction: position - lo as f32,
        }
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

/// Ink coverage of every runtime font pixel: `table[glyph][gy * WIDTH + gx]`.
fn glyph_ink_table() -> &'static [[f32; RUNTIME_FONT_PIXELS]] {
    static TABLE: OnceLock<Vec<[f32; RUNTIME_FONT_PIXELS]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let image = runtime_font_image();
        (0..256u32)
            .map(|glyph| {
                let glyph_x = (glyph % 16) * RUNTIME_FONT_CHAR_WIDTH;
                let glyph_y = (glyph / 16) * RUNTIME_FONT_CHAR_HEIGHT;
                std::array::from_fn(|i| {
                    let gx = i as u32 % RUNTIME_FONT_CHAR_WIDTH;
                    let gy = i as u32 / RUNTIME_FONT_CHAR_WIDTH;
                    glyph_ink(*image.get_pixel(glyph_x + gx, glyph_y + gy)).clamp(0.0, 1.0)
                })
            })
            .collect()
    })
}

pub fn optimize_glyph_colors(
    frame: &FrameSamples,
    cell_x: usize,
    cell_y: usize,
    glyph: u8,
) -> Option<([u8; 3], [u8; 3])> {
    if glyph == b' ' {
        return None;
    }

    let ink_table = &glyph_ink_table()[glyph as usize];
    let base_x = (2 + 2 * cell_x) as f32;
    let base_y = (2 + 2 * cell_y) as f32;

    let mut aa = 0.0f32;
    let mut ab = 0.0f32;
    let mut bb = 0.0f32;
    let mut rhs_a = [0.0f32; 3];
    let mut rhs_b = [0.0f32; 3];

    for gy in 0..RUNTIME_FONT_CHAR_HEIGHT {
        for gx in 0..RUNTIME_FONT_CHAR_WIDTH {
            let ink = ink_table[(gy * RUNTIME_FONT_CHAR_WIDTH + gx) as usize];
            let bg = 1.0 - ink;
            let sample_x = base_x + ((gx as f32 + 0.5) / RUNTIME_FONT_CHAR_WIDTH as f32) * 2.0;
            let sample_y = base_y + ((gy as f32 + 0.5) / RUNTIME_FONT_CHAR_HEIGHT as f32) * 2.0;
            let src = frame.bilinear_rgb(sample_x, sample_y);

            aa += ink * ink;
            ab += ink * bg;
            bb += bg * bg;

            for channel in 0..3 {
                rhs_a[channel] += ink * src[channel];
                rhs_b[channel] += bg * src[channel];
            }
        }
    }

    let det = aa * bb - ab * ab;
    if det.abs() < 1e-6 {
        return None;
    }

    let mut fg = [0u8; 3];
    let mut bk = [0u8; 3];
    for channel in 0..3 {
        let fg_value = (rhs_a[channel] * bb - rhs_b[channel] * ab) / det;
        let bk_value = (aa * rhs_b[channel] - ab * rhs_a[channel]) / det;
        fg[channel] = fg_value.clamp(0.0, 255.0).round() as u8;
        bk[channel] = bk_value.clamp(0.0, 255.0).round() as u8;
    }

    Some((fg, bk))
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

/// Samples the average lightness inside sampling circles for whole cell rows.
///
/// Horizontal tap positions depend only on the column, so they are tabulated once.
struct CircleSampler {
    points: Vec<SamplingPoint>,
    taps: Vec<[f32; 2]>,
    columns: usize,
    /// `[(point * taps + tap) * columns + column]`
    x_taps: Vec<AxisTap>,
}

impl CircleSampler {
    fn new(
        points: Vec<SamplingPoint>,
        taps: Vec<[f32; 2]>,
        columns: usize,
        frame_width: u32,
    ) -> Self {
        let mut x_taps = Vec::with_capacity(points.len() * taps.len() * columns);
        for point in &points {
            for [dx, _] in &taps {
                x_taps.extend((0..columns).map(|cell_x| {
                    let center_x = (2 + 2 * cell_x) as f32 + point.x * 2.0;
                    AxisTap::new(center_x + dx, frame_width)
                }));
            }
        }
        Self {
            points,
            taps,
            columns,
            x_taps,
        }
    }

    /// Averages for cell row `cell_y`, laid out as `[point * columns + column]`.
    fn sample_row(&self, frame: &FrameSamples, cell_y: usize) -> Vec<f32> {
        let mut averages = vec![0.0f32; self.points.len() * self.columns];
        let mut x_taps = self.x_taps.chunks_exact(self.columns);
        for (point, totals) in self
            .points
            .iter()
            .zip(averages.chunks_exact_mut(self.columns))
        {
            let center_y = (2 + 2 * cell_y) as f32 + point.y * 2.0;
            for ([_, dy], x_taps) in self.taps.iter().zip(&mut x_taps) {
                let y = AxisTap::new(center_y + dy, frame.height);
                let (top, bottom) = (frame.lightness_row(y.lo), frame.lightness_row(y.hi));
                let fy = y.fraction;
                for (total, x) in totals.iter_mut().zip(x_taps) {
                    let (lo, hi, fx) = (x.lo as usize, x.hi as usize, x.fraction);
                    *total += (top[lo] * (1.0 - fx) * (1.0 - fy)
                        + top[hi] * fx * (1.0 - fy)
                        + bottom[lo] * (1.0 - fx) * fy
                        + bottom[hi] * fx * fy)
                        .clamp(0.0, 1.0);
                }
            }
            for total in totals {
                *total /= self.taps.len() as f32;
            }
        }
        averages
    }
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
        alphabet.sampling_points.to_vec(),
        circle_taps(alphabet.circle_radius, DEFAULT_SAMPLING_QUALITY),
        columns,
        buffer.width,
    )
    .sample_row(&FrameSamples::new(buffer, materials), cell_y);
    std::array::from_fn(|point| row[point * columns + cell_x])
}

/// What the shape-vector pass sees in one cell, before glyph matching.
#[derive(Debug, Clone, Copy)]
pub enum CellShape {
    Skipped(ShapeVectorSkipReason),
    Vector([f32; 6]),
}

/// Computes [`CellShape`]s. Pure and `Sync`, so cells can be analyzed in parallel.
pub struct ShapeVectorAnalyzer<'a> {
    buffer: &'a SampleBuffer,
    frame: &'a FrameSamples,
    alphabet: &'a ShapeVectorAlphabetData,
    config: &'a ShapeVectorConfig,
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
            water_z,
            sampler: CircleSampler::new(
                points,
                circle_taps(alphabet.circle_radius, config.sampling_quality),
                (buffer.width as usize - 4) / 2,
                buffer.width,
            ),
        }
    }

    /// Analyze cell row `cell_y` into `out`, leaving cells where `skip(x)` untouched.
    pub fn analyze_row(
        &self,
        cell_y: usize,
        out: &mut [Option<CellShape>],
        skip: impl Fn(usize) -> bool,
    ) {
        let lightness = self.sampler.sample_row(self.frame, cell_y);
        for (cell_x, out) in out.iter_mut().enumerate() {
            if !skip(cell_x) {
                *out = Some(self.analyze_cell(cell_x, cell_y, &lightness));
            }
        }
    }

    fn analyze_cell(&self, cell_x: usize, cell_y: usize, lightness: &[f32]) -> CellShape {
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
            return CellShape::Skipped(ShapeVectorSkipReason::Clear);
        }

        if self.water_z > f32::NEG_INFINITY
            && heights.iter().copied().fold(f32::NEG_INFINITY, f32::max) < self.water_z
        {
            return CellShape::Skipped(ShapeVectorSkipReason::Underwater);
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
        CellShape::Vector(vector)
    }
}

/// Match an analyzed cell to a glyph.
///
/// Must be called in row-major cell order: the matcher's LRU cache returns the
/// result of the first vector seen in each quantization bucket.
pub fn match_cell_shape(
    matcher: &mut ShapeVectorMatcher,
    config: &ShapeVectorConfig,
    shape: CellShape,
) -> ShapeVectorDecision {
    let vector = match shape {
        CellShape::Skipped(reason) => return ShapeVectorDecision::skipped(reason, None),
        CellShape::Vector(vector) => vector,
    };
    let effective_threshold = effective_distance_threshold(
        config.distance_threshold,
        vector_contrast(&vector),
        config.contrast_adaptive_threshold_boost,
        config.enable_contrast_adaptive_threshold,
    );
    let (glyph, distance) = matcher.find_glyph_with_distance(vector);
    if distance > effective_threshold {
        return ShapeVectorDecision::threshold_rejected(glyph, distance);
    }
    ShapeVectorDecision::accepted(glyph, distance)
}

#[cfg(test)]
mod tests {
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
    fn test_quantize_to_key_deterministic() {
        let v = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        assert_eq!(quantize_to_key(&v), quantize_to_key(&v));
    }

    #[test]
    fn test_quantize_to_key_distinct() {
        let v1 = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        let v2 = [0.6, 0.5, 0.4, 0.3, 0.2, 0.1];
        assert_ne!(quantize_to_key(&v1), quantize_to_key(&v2));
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
        let mut matcher = ShapeVectorMatcher::new_default();
        let glyph = matcher.find_glyph([0.1, 0.1, 0.3, 0.3, 0.05, 0.05]);
        assert!((0x20..=0x7E).contains(&glyph));
    }

    #[test]
    fn test_cache_hit() {
        let mut matcher = ShapeVectorMatcher::new_default();
        let v = [0.1, 0.2, 0.3, 0.4, 0.05, 0.05];
        let g1 = matcher.find_glyph(v);
        let g2 = matcher.find_glyph(v);
        assert_eq!(g1, g2);
        assert_eq!(matcher.cache_hits, 1);
        assert_eq!(matcher.cache_misses, 1);
    }

    #[test]
    fn test_cache_bounded() {
        let mut matcher = ShapeVectorMatcher::new_default();
        for i in 0..8193u32 {
            let v = [
                (i % 32) as f32 / 32.0,
                ((i / 32) % 32) as f32 / 32.0,
                ((i / 1024) % 32) as f32 / 32.0,
                0.0,
                0.0,
                0.0,
            ];
            matcher.find_glyph(v);
        }
        assert_eq!(matcher.cache.len(), 8192);
    }

    #[test]
    fn test_find_glyph_with_distance_returns_zero_for_exact_match() {
        let entries = [CharacterEntry {
            glyph: b'X',
            vector: [0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
        }];
        let mut matcher = ShapeVectorMatcher::new(ShapeVectorAlphabetId::Default, &entries);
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
        let analyzer = ShapeVectorAnalyzer::new(buf, &frame, default_alphabet(), &config, water_z);
        let mut shapes = [None; 4];
        analyzer.analyze_row(0, &mut shapes, |_| false);
        match_cell_shape(
            &mut ShapeVectorMatcher::new_default(),
            &config,
            shapes[0].unwrap(),
        )
    }

    #[test]
    fn test_glyph_selector_returns_none_for_clear_cells() {
        let buf = SampleBuffer::new(4, 4);
        let materials = test_materials();
        let decision = select_first_cell(&buf, f32::NEG_INFINITY, 0.05);
        assert_eq!(decision.glyph, None);
        assert_eq!(decision.skip_reason, Some(ShapeVectorSkipReason::Clear));
    }

    #[test]
    fn test_glyph_selector_returns_some_for_mesh_cells() {
        let mut buf = SampleBuffer::new(4, 4);
        let materials = test_materials();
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
        let materials = test_materials();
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
        let materials = test_materials();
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
