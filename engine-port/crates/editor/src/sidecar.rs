//! The extended glyphs of the materials of a map, in `<map>.glyph_profile.json`, and the
//! manifest that lists the glyphs that there are.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::assets::Library;
use crate::document::replace_file;
use crate::materials::{ELEVATIONS, Material, SHADES};

const VERSION: u32 = 1;
const KIND: &str = "extended_material_glyph_v1";
/// Relative to the folder that has `assets`.
const MANIFEST: &str = "assets/glyphs/fixtures/extended_glyph_material_additive_v1.json";
pub const MANIFEST_HASH: &str = "8da4013164f7f58ad868f0cbb963d67a350f1e8495a2d59a45556924af7007b3";

type Glyphs = [[u32; SHADES]; ELEVATIONS];

#[derive(Debug, thiserror::Error)]
pub enum SidecarError {
    #[error("{path}: {error}")]
    Io { path: String, error: std::io::Error },
    #[error("{path}: {error}")]
    Json {
        path: String,
        error: serde_json::Error,
    },
    #[error("{0}")]
    Content(String),
}

#[derive(Deserialize)]
struct Profile {
    sidecar_version: u32,
    profile_kind: String,
    glyph_manifest_path: String,
    material_entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    material_id: usize,
    cells: Vec<Cell>,
}

#[derive(Deserialize)]
struct Cell {
    elev: usize,
    shade: usize,
    glyph_id: u32,
}

#[derive(Deserialize)]
struct ManifestFile {
    #[serde(default)]
    admission_set: Vec<u32>,
    entries: Vec<ManifestEntry>,
}

#[derive(Deserialize)]
struct ManifestEntry {
    glyph_id: u32,
    coverage_quadrants: u16,
}

/// How much of its quarters each admitted glyph covers, four bits for one.
#[derive(Debug, Clone, Default)]
pub struct Manifest(HashMap<u32, u16>);

impl Manifest {
    /// The one that the editor uses. Empty if the file is missing.
    pub fn of_editor(library: &Library) -> Self {
        Self::load(library, MANIFEST).unwrap_or_default()
    }

    fn load(library: &Library, path: &str) -> Result<Self, SidecarError> {
        let base = library
            .root()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""));
        let file: ManifestFile = read(&base.join(path))?;
        let admitted: HashSet<u32> = file.admission_set.into_iter().collect();
        let entries = file.entries.into_iter();
        let entries = entries.filter(|entry| admitted.contains(&entry.glyph_id));
        Ok(Self(
            entries
                .map(|e| (e.glyph_id, e.coverage_quadrants))
                .collect(),
        ))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn admits(&self, glyph: u32) -> bool {
        self.0.contains_key(&glyph)
    }

    /// 0 if it is not known.
    pub fn coverage(&self, glyph: u32) -> u16 {
        self.0.get(&glyph).copied().unwrap_or(0)
    }

    /// All admitted glyphs in order.
    pub fn glyphs(&self) -> Vec<u32> {
        let mut glyphs: Vec<u32> = self.0.keys().copied().collect();
        glyphs.sort_unstable();
        glyphs
    }
}

/// The glyph of code page 437 that covers about the same as an extended one, as the game
/// shows it.
pub fn display_glyph(coverage: u16) -> Option<u8> {
    let quarter = |i: u16| coverage >> (4 * i) & 0xF;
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

fn read<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<T, SidecarError> {
    let text = std::fs::read_to_string(path).map_err(|error| SidecarError::Io {
        path: path.display().to_string(),
        error,
    })?;
    serde_json::from_str(&text).map_err(|error| SidecarError::Json {
        path: path.display().to_string(),
        error,
    })
}

fn path_of(map: &Path) -> PathBuf {
    let mut path = OsString::from(map);
    path.push(".glyph_profile.json");
    path.into()
}

/// The extended glyphs for the materials of a map, 0 where there is none.
///
/// C++ also compares the hash of the manifest and refuses its own maps with extended glyphs,
/// whose hash is an old one.
pub fn load(map: &Path, library: &Library) -> Result<Vec<Glyphs>, SidecarError> {
    let path = path_of(map);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let profile: Profile = read(&path)?;
    if profile.sidecar_version != VERSION || profile.profile_kind != KIND {
        return Err(SidecarError::Content("unknown kind of profile".into()));
    }
    let manifest = Manifest::load(library, &profile.glyph_manifest_path)?;
    let mut materials = vec![Glyphs::default(); 256];
    for entry in profile.material_entries {
        for cell in entry.cells {
            let place = materials.get_mut(entry.material_id);
            let place = place.and_then(|m| m.get_mut(cell.elev)?.get_mut(cell.shade));
            match place {
                Some(place) if manifest.admits(cell.glyph_id) => *place = cell.glyph_id,
                Some(_) => {
                    let error = format!("glyph {} is not admitted", cell.glyph_id);
                    return Err(SidecarError::Content(error));
                }
                None => return Err(SidecarError::Content("no such material cell".into())),
            }
        }
    }
    Ok(materials)
}

/// Write the profile of a map, or remove it if there are no extended glyphs.
pub fn save(map: &Path, materials: &[Material]) -> std::io::Result<()> {
    let path = path_of(map);
    let entries: Vec<String> = materials
        .iter()
        .enumerate()
        .filter(|(_, material)| material.extended_count() > 0)
        .map(|(id, material)| entry_text(id, material))
        .collect();
    if entries.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let text = format!(
        "{{\n  \"sidecar_version\": {VERSION},\n  \"profile_kind\": \"{KIND}\",\n  \
         \"content_pack_id\": \"material.additive.v1\",\n  \
         \"glyph_manifest_hash\": \"{MANIFEST_HASH}\",\n  \
         \"glyph_manifest_path\": \"{MANIFEST}\",\n  \
         \"material_entries\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    replace_file(&path, text.as_bytes())
}

fn entry_text(id: usize, material: &Material) -> String {
    let mut text = format!("    {{\n      \"material_id\": {id},\n      \"cells\": [\n");
    let mut separator = "";
    for (elev, row) in material.extended.iter().enumerate() {
        for (shade, glyph) in row.iter().enumerate().filter(|(_, glyph)| **glyph != 0) {
            let _ = write!(
                text,
                "{separator}        {{\"elev\": {elev}, \"shade\": {shade}, \"glyph_id\": {glyph}}}"
            );
            separator = ",\n";
        }
    }
    text + "\n      ]\n    }"
}
