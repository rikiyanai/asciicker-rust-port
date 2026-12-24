//! Extended glyphs of terrain materials, from `<map>.a3d.glyph_profile.json`, and of
//! sprites, from `<sprite>.xp.glyph_profile.json`.
//!
//! A profile names, for some materials, heights and light levels, a glyph outside of code
//! page 437. The manifest it refers to says how much of its four quarters such a glyph
//! covers. Port of `material_sidecar.cpp`, `glyph_sidecar.cpp`
//! and `glyph_manifest.cpp`.
//!
//! C++ also refuses profiles whose hash of the manifest is not that of the file. All
//! profiles that come with its maps have an old one, so their maps can not be loaded there.
//! Here the hash is not checked.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use super::xp_sprite::XpSprite;
use crate::files;

/// Above the code page and below the ids C++ reserves for "none" and "unresolved".
const EXTENDED_IDS: std::ops::Range<u32> = 256..0xFFFF_FFFE;

#[derive(Debug, Error)]
pub enum GlyphProfileError {
    #[error("cannot read {path}: {error}")]
    Read { path: String, error: std::io::Error },
    #[error("{path} is not a glyph file: {error}")]
    Json {
        path: String,
        error: serde_json::Error,
    },
    #[error("{0}")]
    Content(String),
}

/// A glyph outside of code page 437.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtendedGlyph {
    pub id: u32,
    /// Four bits per quarter, from the lowest: bottom left, bottom right, top left, top right.
    pub coverage: u16,
}

impl ExtendedGlyph {
    /// The glyph of code page 437 that covers about the same, or None for one that covers
    /// nothing, which C++ draws as an error.
    pub fn cp437(self) -> Option<u8> {
        let quarter = |i: u16| (self.coverage >> (4 * i)) & 0xF;
        let [bottom, top] = [quarter(0) + quarter(1), quarter(2) + quarter(3)];
        let [left, right] = [quarter(0) + quarter(2), quarter(1) + quarter(3)];
        Some(match bottom + top {
            0 => return None,
            56.. => 219,
            _ if top >= 2 * bottom && top >= 4 => 223,
            _ if bottom >= 2 * top && bottom >= 4 => 220,
            _ if left >= 2 * right && left >= 4 => 221,
            _ if right >= 2 * left && right >= 4 => 222,
            40.. => 178,
            24.. => 177,
            _ => 176,
        })
    }
}

/// Glyphs of a material by height and light level.
pub type MaterialGlyphs = [[Option<ExtendedGlyph>; 16]; 4];

#[derive(Deserialize)]
struct Profile {
    sidecar_version: u32,
    profile_kind: String,
    glyph_manifest_path: String,
    material_entries: Vec<ProfileEntry>,
}

#[derive(Deserialize)]
struct ProfileEntry {
    material_id: u8,
    cells: Vec<ProfileCell>,
}

#[derive(Deserialize)]
struct ProfileCell {
    elev: usize,
    shade: usize,
    glyph_id: u32,
}

#[derive(Deserialize)]
struct Manifest {
    manifest_version: u32,
    profile_kind: String,
    entries: Vec<ManifestEntry>,
    #[serde(default)]
    admission_set: Vec<u32>,
}

#[derive(Deserialize)]
struct ManifestEntry {
    glyph_id: u32,
    coverage_quadrants: u16,
}

/// The glyphs of the materials of `map`; none if it has no profile. The profile names its
/// manifest relative to `base`.
pub fn load_glyph_profile(
    map: &Path,
    base: &Path,
) -> Result<HashMap<u8, MaterialGlyphs>, GlyphProfileError> {
    let Some(path) = profile_of(map) else {
        return Ok(HashMap::new());
    };
    let profile: Profile = read_json(&path)?;
    if profile.sidecar_version != 1 || profile.profile_kind != "extended_material_glyph_v1" {
        return Err(content("the glyph profile is of an unknown kind"));
    }
    let manifest: Manifest = read_json(&base.join(&profile.glyph_manifest_path))?;
    material_glyphs(profile.material_entries, manifest)
}

fn profile_of(file: &Path) -> Option<PathBuf> {
    let mut path = file.as_os_str().to_owned();
    path.push(".glyph_profile.json");
    let path = PathBuf::from(path);
    files::is_file(&path).then_some(path)
}

#[derive(Deserialize)]
struct SpriteProfile {
    sidecar_version: u32,
    profile_kind: String,
    content_pack_id: String,
    #[serde(default)]
    glyph_manifest_path: Option<String>,
}

/// Replaces the extended glyphs of the sprite read from `path` by '?', which is what C++
/// draws for them. They have to be in the manifest that the profile of the sprite names.
pub fn admit_sprite_glyphs(
    sprite: &mut XpSprite,
    path: &Path,
    base: &Path,
) -> Result<(), GlyphProfileError> {
    // Of the layers above the third only glyphs of the code page have a meaning.
    let layers = sprite.layers.iter_mut().take(3);
    let mut cells: Vec<_> = layers
        .flat_map(|layer| &mut layer.cells)
        .filter(|cell| cell.glyph > 255)
        .collect();
    let Some(profile) = profile_of(path).filter(|_| !cells.is_empty()) else {
        return Ok(()); // `SpriteAtlas::from_xp` refuses extended glyphs.
    };
    let profile: SpriteProfile = read_json(&profile)?;
    if profile.sidecar_version != 1 || profile.profile_kind != "extended_glyph_v1" {
        return Err(content("the glyph profile is of an unknown kind"));
    }
    let named = profile.glyph_manifest_path.filter(|path| !path.is_empty());
    let manifest =
        named.unwrap_or_else(|| format!("assets/glyphs/fixtures/{}.json", profile.content_pack_id));
    let coverages = coverages(read_json(&base.join(manifest))?)?;
    for cell in &mut cells {
        if !coverages.contains_key(&cell.glyph) {
            return Err(content(format!("unknown glyph {}", cell.glyph)));
        }
        cell.glyph = b'?' as u32;
    }
    Ok(())
}

/// What the admitted glyphs of the manifest cover.
fn coverages(manifest: Manifest) -> Result<HashMap<u32, u16>, GlyphProfileError> {
    if manifest.manifest_version != 1 || manifest.profile_kind != "extended_glyph_v1" {
        return Err(content("the glyph manifest is of an unknown kind"));
    }
    let mut coverages = HashMap::new();
    for entry in manifest.entries {
        let id = entry.glyph_id;
        if !EXTENDED_IDS.contains(&id) || coverages.insert(id, entry.coverage_quadrants).is_some() {
            return Err(content(format!("the manifest can not define glyph {id}")));
        }
    }
    let admitted: HashSet<u32> = manifest.admission_set.into_iter().collect();
    coverages.retain(|id, _| admitted.is_empty() || admitted.contains(id));
    Ok(coverages)
}

fn material_glyphs(
    entries: Vec<ProfileEntry>,
    manifest: Manifest,
) -> Result<HashMap<u8, MaterialGlyphs>, GlyphProfileError> {
    let coverages = coverages(manifest)?;
    let mut materials: HashMap<u8, MaterialGlyphs> = HashMap::new();
    for entry in entries {
        let glyphs = materials.entry(entry.material_id).or_default();
        for cell in entry.cells {
            let (material, id) = (entry.material_id, cell.glyph_id);
            let place = format!("material {material}, {}, {}", cell.elev, cell.shade);
            let Some(slot) = glyphs
                .get_mut(cell.elev)
                .and_then(|r| r.get_mut(cell.shade))
            else {
                return Err(content(format!("{place} does not exist")));
            };
            let Some(&coverage) = coverages.get(&id) else {
                return Err(content(format!("{place} has the unknown glyph {id}")));
            };
            if slot.replace(ExtendedGlyph { id, coverage }).is_some() {
                return Err(content(format!("{place} has two glyphs")));
            }
        }
    }
    Ok(materials)
}

fn content(message: impl Into<String>) -> GlyphProfileError {
    GlyphProfileError::Content(message.into())
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<T, GlyphProfileError> {
    let name = || path.display().to_string();
    let bytes = files::read(path).map_err(|error| GlyphProfileError::Read {
        path: name(),
        error,
    })?;
    serde_json::from_slice(&bytes).map_err(|error| GlyphProfileError::Json {
        path: name(),
        error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_loader::xp_sprite::parse_xp;
    use crate::render::sprite_atlas::SpriteAtlas;

    #[test]
    fn coverage_chooses_a_similar_glyph() {
        let cases = [
            (0x0000, None),
            (0xFFFF, Some(219)),
            (0x4400, Some(223)),
            (0x0044, Some(220)),
            (0x0404, Some(221)),
            (0x4040, Some(222)),
            (0xAAAA, Some(178)),
            (0x6666, Some(177)),
            (0x1111, Some(176)),
            (0x0100, Some(176)),
        ];
        for (coverage, glyph) in cases {
            let extended = ExtendedGlyph { id: 512, coverage };
            assert_eq!(extended.cp437(), glyph, "{coverage:04x}");
        }
    }

    /// These files are from the C++ runtime. It accepts and refuses the same.
    #[test]
    fn sprites_need_a_manifest_for_extended_glyphs() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"));
        let load = |name: &str| {
            let path = base.join("assets/glyphs/fixtures").join(name);
            let mut sprite = parse_xp(&std::fs::read(&path).expect("file")).expect("sprite");
            admit_sprite_glyphs(&mut sprite, &path, base).map_err(|error| error.to_string())?;
            SpriteAtlas::from_xp(&sprite).map_err(|error| error.to_string())
        };
        let valid = load("fl4131_phase2_valid.xp").expect("sprite");
        assert_eq!(valid.frames[0][0].gl, b'?');
        for name in ["unadmitted", "missing_manifest", "nosidecar"] {
            assert!(load(&format!("fl4131_phase2_{name}.xp")).is_err(), "{name}");
        }
    }

    fn glyphs(cells: &str) -> Result<HashMap<u8, MaterialGlyphs>, GlyphProfileError> {
        let entries = format!(r#"[{{"material_id": 7, "cells": [{cells}]}}]"#);
        let manifest = r#"{"manifest_version": 1, "profile_kind": "extended_glyph_v1",
            "entries": [{"glyph_id": 512, "coverage_quadrants": 17}, {"glyph_id": 513, "coverage_quadrants": 1}],
            "admission_set": [512]}"#;
        let entries = serde_json::from_str(&entries).expect("profile");
        material_glyphs(entries, serde_json::from_str(manifest).expect("manifest"))
    }

    #[test]
    fn profiles_with_mistakes_are_refused() {
        let good = r#"{"elev": 3, "shade": 15, "glyph_id": 512}"#;
        let glyph = glyphs(good).expect("profile")[&7][3][15].expect("glyph");
        assert_eq!((glyph.id, glyph.coverage), (512, 17));

        let twice = format!("{good}, {good}");
        let bad = [
            twice.as_str(),
            r#"{"elev": 4, "shade": 0, "glyph_id": 512}"#,
            r#"{"elev": 0, "shade": 16, "glyph_id": 512}"#,
            r#"{"elev": 0, "shade": 0, "glyph_id": 513}"#,
            r#"{"elev": 0, "shade": 0, "glyph_id": 65}"#,
        ];
        for cells in bad {
            assert!(glyphs(cells).is_err(), "{cells}");
        }
    }
}
