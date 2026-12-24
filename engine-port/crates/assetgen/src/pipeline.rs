//! From a [`Job`] to a checked .xp file: load, clear the background, add the reflections, cut
//! into frames, convert to cells, assemble, check.

use std::io::Write;
use std::path::{Path, PathBuf};

use asciicker_viewer::sheet::{Cell, MAGENTA};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::background::{self, Background};
use crate::blender::{self, Scene};
use crate::gates::{self, Gate};
use crate::normalize::{Normalized, normalize, write_json};
use crate::picture::Picture;
use crate::template::Template;
use crate::trace::{self, Trace, Utc};
use crate::xp::{self, Cells, Layout};
use crate::{Result, fail, glyphs, subcell};

/// What the wizard found out.
#[derive(Debug, Clone)]
pub struct Job {
    /// Names the files that come out.
    pub name: String,
    pub source: Source,
    pub angles: usize,
    /// Frames of each animation.
    pub frames: Vec<usize>,
    /// Width and height of a frame in a picture, a multiple of 12.
    pub cell: usize,
    /// Whether transparent pixels are background even with [`Background::KeyColor`].
    pub transparency: bool,
    pub background: Background,
    pub template: Option<Template>,
}

#[derive(Debug, Clone)]
pub enum Source {
    Picture(PathBuf),
    Blender(Scene),
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Self::Picture(path) => path,
            Self::Blender(scene) => &scene.file,
        }
    }
}

/// How a frame becomes cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Converter {
    /// 12x12 px per cell, see [`glyphs`].
    Standard,
    /// 2x2 px per cell, see [`subcell`].
    Quality,
}

impl Converter {
    /// The converter for frames whose longer side is `size` pixels.
    pub fn for_size(size: usize) -> Self {
        if size > 2 * glyphs::SIZE {
            Self::Quality
        } else {
            Self::Standard
        }
    }

    /// Pixels per cell in each direction.
    pub fn cell(self) -> usize {
        match self {
            Self::Standard => glyphs::SIZE,
            Self::Quality => subcell::SIZE,
        }
    }

    fn convert(self, frame: &Picture) -> Vec<Cell> {
        match self {
            Self::Standard => glyphs::convert(frame),
            Self::Quality => subcell::convert(frame),
        }
    }
}

/// Runs the job, with its files in `staging` and its progress in `out`. Gives the .xp file.
pub fn run(job: &Job, staging: &Path, out: &mut dyn Write) -> Result<PathBuf> {
    if Path::new(&job.name).file_name() != Some(job.name.as_ref()) {
        fail!("'{}' cannot be the name of a file", job.name);
    }
    let trace = Trace::new(staging, &job.name)?;
    if let Some(path) = trace.log_path() {
        writeln!(out, "   [DEBUG] Trace log: {}", path.display())?;
    }
    let mut run = Run {
        job,
        staging,
        out,
        trace,
    };
    let result = run.all();
    run.trace.log("pipeline_end", || match &result {
        Ok(path) => json!({ "status": "ok", "output_path": path }),
        Err(error) => json!({ "status": "error", "error": error.to_string() }),
    })?;
    result
}

/// Frames of one size in the order of the layout.
struct Frames {
    pictures: Vec<Picture>,
    layout: Layout,
}

struct Run<'a> {
    job: &'a Job,
    staging: &'a Path,
    out: &'a mut dyn Write,
    trace: Trace,
}

impl Run<'_> {
    fn all(&mut self) -> Result<PathBuf> {
        let job = self.job;
        let asked = Layout {
            angles: job.angles,
            animations: job.frames.clone(),
        };
        asked.check()?;
        self.trace.log("pipeline_start", || {
            json!({
                "asset_name": job.name,
                "image_path": job.source.path(),
                "source_type": match job.source {
                    Source::Picture(_) => "file",
                    Source::Blender(_) => "blender",
                },
                "template_name": job.template.as_ref().map(|template| &template.name),
                "angles": job.angles,
                "frames": job.frames,
            })
        })?;

        writeln!(self.out, "Stage 1/4: Generation...")?;
        let picture = self.load()?;
        let picture = background::align(picture, job.background, job.transparency, self.out)?;
        if picture.is_empty() {
            fail!(
                "All pixels are transparent after background alignment -- nothing to convert. \
                 Verify that the source image has visible content."
            );
        }
        self.trace.picture("stage1_bg", || picture.clone())?;
        let sheet = background::with_reflection(&picture);
        writeln!(
            self.out,
            "   ✓ Reflections generated (new size: ({}, {}))",
            sheet.width, sheet.height
        )?;

        writeln!(self.out, "Stage N0: Input normalization...")?;
        let frames = match self.find_frames(&sheet, &asked) {
            Ok(frames) => frames,
            Err(error) => {
                writeln!(
                    self.out,
                    "   Stage N0: Normalization failed ({error}), using the cell grid"
                )?;
                self.trace
                    .log("stage_n0_failed", || json!({ "error": error.to_string() }))?;
                self.cut_grid(&sheet, asked)?
            }
        };
        self.trace.picture("stage2_slice_grid", || {
            compose(&frames.pictures, frames.layout.columns())
        })?;

        let cells = self.convert(&frames)?;
        writeln!(self.out, "Stage 4/4: Assembly...")?;
        let path = std::path::absolute(self.staging)?
            .join("xp")
            .join(format!("{}_auto.xp", job.name));
        xp::save(&path, &frames.layout, &cells)?;
        xp::validate(&path)?;
        writeln!(self.out, "   Saved to {}", path.display())?;
        self.trace.log("assembly_done", || {
            json!({ "output_path": path, "angles": frames.layout.angles, "anims": frames.layout.animations })
        })?;
        self.trace.picture("stage4_roundtrip_from_xp", || {
            glyphs::draw(&cells.cells, cells.width, MAGENTA)
        })?;
        self.check(&cells, &sheet, &path)?;
        Ok(path)
    }

    fn load(&mut self) -> Result<Picture> {
        let job = self.job;
        let mut picture = match &job.source {
            Source::Picture(path) => Picture::open(path)?,
            Source::Blender(scene) => {
                let frames = job.frames.iter().sum();
                blender::render(scene, &job.name, job.angles, frames, self.staging, self.out)?
            }
        };
        writeln!(
            self.out,
            "   Loaded image: ({}, {})",
            picture.width, picture.height
        )?;
        self.trace.log("input_loaded", || {
            json!({
                "image_size": [picture.width, picture.height],
                "image_mode": if picture.alpha.is_some() { "RGBA" } else { "RGB" },
            })
        })?;
        if picture.alpha.is_none() && job.background != Background::None {
            background::replace_uniform(&mut picture);
        }
        let Some(template) = &job.template else {
            return Ok(picture);
        };
        let path = job.source.path();
        if let Some(name) = path.file_name() {
            let copy = self.staging.join("inputs").join(name);
            if !same_file(path, &copy) {
                std::fs::create_dir_all(self.staging.join("inputs"))?;
                std::fs::copy(path, &copy)?;
                writeln!(self.out, "   Copied input file to {}", copy.display())?;
            }
        }
        let picture = template.fit(
            picture,
            trace::enabled("ASSET_PIPELINE_ENABLE_AUTO_DOWNSCALE"),
        )?;
        writeln!(
            self.out,
            "   Dimensions validated: ({}, {})",
            picture.width, picture.height
        )?;
        Ok(picture)
    }

    /// Stage N0: the sprites of the sheet, wherever they are.
    fn find_frames(&mut self, sheet: &Picture, asked: &Layout) -> Result<Frames> {
        let folder = self.staging.join("normalized").join(&self.job.name);
        // Frames of an earlier run would mix with the new ones.
        if folder.join("frames").is_dir() {
            std::fs::remove_dir_all(folder.join("frames"))?;
        }
        let source = self.job.source.path().to_string_lossy();
        let found = normalize(sheet, &self.job.name, &source, &folder)?;
        let layout = layout_of(&found, asked)?;
        writeln!(
            self.out,
            "   ✓ Normalized: {} angles, {} frames each with reflections, confidence={:.2}",
            layout.angles,
            layout.columns(),
            found.confidence
        )?;
        if layout != *asked {
            writeln!(
                self.out,
                "   Note: the sheet shows angles={}, frames={:?}, not angles={}, frames={:?}.",
                layout.angles, layout.animations, asked.angles, asked.animations
            )?;
        }
        self.trace.log(
            "stage_n0_complete",
            || json!({ "rows": found.rows, "confidence": found.confidence, "output_dir": folder }),
        )?;
        Ok(Frames {
            pictures: found.frames,
            layout,
        })
    }

    /// Cuts the grid the user described, from the top left; the sheet has its reflection right.
    fn cut_grid(&mut self, sheet: &Picture, layout: Layout) -> Result<Frames> {
        writeln!(self.out, "Stage 2/4: Slicing...")?;
        let cell = match &self.job.source {
            Source::Picture(_) => self.job.cell,
            Source::Blender(scene) => scene.frame_size(),
        };
        let (columns, rows) = (layout.columns() / 2, layout.angles);
        let picture = sheet.crop(0, 0, sheet.width / 2, sheet.height);
        let described = format!(
            "{rows} angles with {columns} frames of {cell}x{cell} px in a picture of {}x{} px",
            picture.width, picture.height
        );
        if (columns - 1) * cell >= picture.width || (rows - 1) * cell >= picture.height {
            fail!("Some frames lie outside the picture: {described}.");
        }
        let (width, height) = (columns * cell, rows * cell);
        if (width, height) != (picture.width, picture.height) {
            writeln!(
                self.out,
                "   Note: the grid does not fit exactly: {described}."
            )?;
        }
        let mut grid = Picture::new(width, height, MAGENTA);
        grid.paste(&picture, 0, 0);
        let grid = background::with_reflection(&grid);
        let pictures: Vec<_> = (0..rows * columns * 2)
            .map(|i| (i % (columns * 2) * cell, i / (columns * 2) * cell))
            .map(|(x, y)| grid.crop(x, y, cell, cell))
            .collect();
        writeln!(self.out, "   Sliced into {} frames", pictures.len())?;
        self.trace.log(
            "slicing",
            || json!({ "actual_frames": pictures.len(), "angles": layout.angles, "cell": cell }),
        )?;
        if let Some(template) = &self.job.template {
            self.draw_template(template, &pictures, &layout)?;
        }
        Ok(Frames { pictures, layout })
    }

    /// The extra pictures that a template asks for.
    fn draw_template(
        &mut self,
        template: &Template,
        pictures: &[Picture],
        layout: &Layout,
    ) -> Result<()> {
        let name = &self.job.name;
        if template.debug.save_intermediate {
            let file = format!("sheets/{name}_intermediate_{}.png", Utc::now().stamp());
            let path = self.staging.join(file);
            compose(pictures, layout.columns()).save(&path)?;
            writeln!(self.out, "   ✓ Intermediate sheet: {}", path.display())?;
        }
        if let Some((file, labels)) = template.labels(name) {
            let path = self.staging.join(file);
            labels.save(&path)?;
            writeln!(self.out, "   ✓ Debug sheet: {}", path.display())?;
        }
        Ok(())
    }

    fn convert(&mut self, frames: &Frames) -> Result<Cells> {
        writeln!(self.out, "Stage 3/4: Processing...")?;
        let first = &frames.pictures[0];
        let size = first.width.max(first.height);
        let converter = Converter::for_size(size);
        match converter {
            Converter::Standard => {
                writeln!(
                    self.out,
                    "   Processor mode: standard (12px glyph matching)"
                )?;
            }
            Converter::Quality => writeln!(
                self.out,
                "   Processor mode: quality (subcell dithering), frame size {size}px exceeds {}px",
                2 * glyphs::SIZE
            )?,
        }
        let converted: Vec<_> = (frames.pictures.iter())
            .map(|frame| converter.convert(frame))
            .collect();
        writeln!(self.out, "   Processed {} frames", converted.len())?;
        self.trace.log("processor_summary", || {
            let cells = converted.iter().flatten();
            let empty = cells.clone().filter(|cell| matches!(cell.glyph, 0 | 32));
            json!({
                "mode": format!("{converter:?}").to_lowercase(),
                "total_cells": cells.clone().count(),
                "empty_cells": empty.count(),
            })
        })?;
        let cells = xp::arrange(&converted, first.width / converter.cell(), &frames.layout)?;
        self.trace
            .picture("stage3_processed_preview", || blocks(&cells))?;
        Ok(cells)
    }

    /// Checks the result and records the job.
    fn check(&mut self, cells: &Cells, sheet: &Picture, path: &Path) -> Result<()> {
        let gates = gates::check(cells, sheet);
        let id = Uuid::new_v4().simple().to_string()[..8].to_owned();
        let manifest = self.staging.join(&id).join("manifest.json");
        write_json(&manifest, &self.manifest(&id, path, gates::score(&gates)))?;
        writeln!(self.out, "   Auto mode manifest: {}", manifest.display())?;
        self.trace.log(
            "output_quality_gates",
            || json!({ "gates": gates.iter().map(Gate::to_json).collect::<Vec<_>>() }),
        )?;
        self.trace.picture("coherence_contact", || {
            let drawn = glyphs::draw(&cells.cells, cells.width, [0; 3]);
            let source = sheet.resize_lanczos(drawn.width, drawn.height);
            let mut both = Picture::new(2 * drawn.width + 4, drawn.height, [128; 3]);
            both.paste(&source, 0, 0);
            both.paste(&drawn, drawn.width + 4, 0);
            both
        })?;
        let failed: Vec<&str> = (gates.iter())
            .filter(|gate| gate.hard && !gate.passed)
            .map(|gate| gate.name)
            .collect();
        if !failed.is_empty() {
            fail!(
                "Output quality gate(s) failed: {}. XP file: {}",
                failed.join(", "),
                path.display()
            );
        }
        for gate in gates.iter().filter(|gate| !gate.passed) {
            writeln!(
                self.out,
                "   Warning: {} low (correlation={:.3})",
                gate.name, gate.score
            )?;
        }
        Ok(())
    }

    /// The record of the job, in the form that the web tools of the original read.
    fn manifest(&self, id: &str, path: &Path, score: f64) -> Value {
        let input = self.job.source.path();
        let node = |name: &str, parent: Option<String>, stage, kind, file: &Path| {
            json!({
                "id": format!("{name}_{id}"),
                "parent_id": parent,
                "stage": stage,
                "track_id": if parent.is_some() { "auto" } else { stage },
                "settings_snapshot": { "mode": "auto" },
                "artifact_kind": kind,
                "artifact_path": file,
                "artifact_refs": [],
                "child_count": 0,
                "quality_score": if parent.is_some() { score } else { 0.0 },
                "source_cell_px": null,
                "target_cell_px": 12,
                "status": if parent.is_some() { "promoted" } else { "active" },
                "thumbnail_path": null,
                "score_type": if parent.is_some() { "measured" } else { "heuristic" },
                "process_mode": null,
            })
        };
        let root = format!("root_{id}");
        json!({
            "job_id": id,
            "input_path": input,
            "branch_tree": {
                "root_id": root,
                "nodes": [
                    node("proc_auto", Some(root.clone()), "process", "xp_file", path),
                    node("root", None, "upload", "image", input),
                ],
                "pruned_warnings": [],
            },
            "created_at": Utc::now().iso(),
            "version": "1.0",
        })
    }
}

/// The layout of the sprites that were found. The animations the user named stay, if their
/// frames are as many as those in a row.
fn layout_of(found: &Normalized, asked: &Layout) -> Result<Layout> {
    let columns = found.rows[0];
    if found.rows.iter().any(|&other| other != columns) {
        fail!("the rows have unequal numbers of sprites: {:?}", found.rows);
    }
    if !columns.is_multiple_of(2) {
        fail!("{columns} sprites in a row, reflections included, is not an even number");
    }
    let layout = Layout {
        angles: found.rows.len(),
        animations: if columns == asked.columns() {
            asked.animations.clone()
        } else {
            vec![columns / 2]
        },
    };
    layout.check()?;
    Ok(layout)
}

/// All frames in one picture.
fn compose(frames: &[Picture], columns: usize) -> Picture {
    let (width, height) = (frames[0].width, frames[0].height);
    let rows = frames.len().div_ceil(columns);
    let mut sheet = Picture::new(columns * width, rows * height, [0; 3]);
    for (i, frame) in frames.iter().enumerate() {
        sheet.paste(frame, i % columns * width, i / columns * height);
    }
    sheet
}

/// The cells as squares of their background, with a smaller one for the glyph.
fn blocks(cells: &Cells) -> Picture {
    const SIZE: usize = glyphs::SIZE;
    let height = cells.cells.len() / cells.width;
    let mut picture = Picture::new(cells.width * SIZE, height * SIZE, [0; 3]);
    for (i, cell) in cells.cells.iter().enumerate() {
        let (x, y) = (i % cells.width * SIZE, i / cells.width * SIZE);
        picture.fill(x, y, SIZE, SIZE, cell.bg);
        if !matches!(cell.glyph, 0 | 32) {
            picture.fill(x + 3, y + 3, 6, 6, cell.fg);
        }
    }
    picture
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
