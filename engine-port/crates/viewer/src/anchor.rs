//! The inspector for body regions: which cells of a frame are face, arms, armour and so on,
//! where the frame lies in the sheet, and what is known about the layers.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::browser::{Asset, POLL, beside, boxed, column_numbers, sheet_files};
use crate::semantic::transparency;
use crate::sheet::{Cell, MAGENTA, Rgb, Sheet};
use crate::terminal::{CLEAR, CLOSE_SCREEN, Key, OPEN_SCREEN, Terminal};
use crate::text::{RESET, bg, cp437, fg, pad, plain, python_text, widest};
use crate::uv_data::{Region, RegionMap, UvData};
use crate::{Error, Result, fail, resolve};

const TINTS: [Rgb; 8] = [
    [200, 60, 60],
    [60, 200, 60],
    [80, 80, 220],
    [200, 200, 60],
    [200, 60, 200],
    [60, 200, 200],
    [220, 140, 60],
    [140, 80, 220],
];
const GREY: Rgb = [128, 128, 128];

const AUTOPLAY: Duration = Duration::from_millis(800);
const READ_ONLY: &str = "Blocked: standalone UV/body inspector is read-only";

/// Order of the bands in a body map.
const SLOTS: [&str; 6] = ["body", "head", "armor", "weapon", "shield", "mount"];

/// Where the inspector finds its files.
pub struct Files<'a> {
    pub data: UvData,
    /// The JSON file the data came from; `None` for the packed data.
    pub path: Option<&'a Path>,
    pub sheets: &'a Path,
    pub root: &'a Path,
}

pub struct Inspector {
    map: RegionMap,
    file_name: String,
    asset: Asset,
    /// First layer that is drawn; the ones above lie over it.
    layer: usize,
    /// Region of a cell at (angle, column, row).
    assigned: HashMap<(usize, usize, usize), usize>,
    angle: usize,
    animation: usize,
    frame: usize,
    projection: usize,
    cursor: (usize, usize),
    selected: BTreeSet<(usize, usize)>,
    corner: Option<(usize, usize)>,
    half_blocks: bool,
    status: String,
    /// Time of the last automatic turn while autoplay is on.
    turned: Option<Duration>,
    focus: Option<usize>,
    body_map: Option<Sheet>,
    show_body_map: bool,
    show_composite: bool,
    show_grid: bool,
    skins: Vec<Asset>,
    skin: usize,
    skin_folders: Vec<PathBuf>,
    cards: Vec<Value>,
    card: usize,
    show_evidence: bool,
}

/// How a cell is marked.
#[derive(Default, Clone, Copy)]
struct Marks {
    tint: Option<Rgb>,
    cursor: bool,
    selected: bool,
    border: bool,
}

fn draw(cell: Cell, marks: Marks) -> String {
    let blend = |tint: Rgb| {
        std::array::from_fn(|i| ((u16::from(cell.bg[i]) + u16::from(tint[i])) / 2) as u8)
    };
    let style = match (marks.cursor, marks.selected, marks.border) {
        (true, true, _) => "\x1b[1;4;7m",
        (true, false, _) => "\x1b[1;4m",
        (false, true, true) => "\x1b[4;7m",
        (false, true, false) => "\x1b[7m",
        (false, false, true) => "\x1b[2;4m",
        (false, false, false) => "",
    };
    let back = marks.tint.map_or(cell.bg, blend);
    format!(
        "{}{}{style}{}{RESET}",
        fg(cell.fg),
        bg(back),
        cp437(cell.glyph)
    )
}

/// The sheet a region map belongs to. It must lie beside the map or in the folder of the
/// sheets, so that a map cannot point to any file of the system.
fn reference_sheet(files: &Files) -> Result<PathBuf> {
    let reference = &files.data.regions.reference_xp;
    let name = Path::new(reference).file_name().unwrap_or_default();
    let (path, beside) = match files.path {
        Some(map) => {
            let folder = resolve(map);
            let folder = folder.parent().unwrap_or(Path::new(""));
            (resolve(&folder.join(reference)), Some(folder.to_path_buf()))
        }
        None => (resolve(&files.sheets.join(name)), None),
    };
    let trusted = path.starts_with(resolve(files.sheets))
        || beside.is_some_and(|folder| path.starts_with(folder));
    if !trusted {
        fail!("reference_xp escapes trusted directories: {reference}");
    }
    if reference.is_empty() || !path.is_file() {
        fail!(
            "reference XP not found: {reference} (at: {})",
            path.display()
        );
    }
    Ok(path)
}

impl Inspector {
    /// Opens the map for one picture (`once`) or for a session, which also looks for skins,
    /// a body map and evidence.
    pub fn open(files: &Files, once: bool) -> Result<Self> {
        let path = reference_sheet(files)?;
        let asset = Asset::open(&path)?;
        let map = files.data.regions.clone();
        let layer = map.semantic_layer.min(asset.layers() - 1);
        let mut assigned = HashMap::new();
        for (&angle, regions) in &map.frames {
            for (index, region) in regions.iter().enumerate() {
                assigned.extend(region.cells.iter().map(|&(x, y)| ((angle, x, y), index)));
            }
        }
        let status = format!(
            "Loaded {} ({} angles, {}x{})",
            files.data.file_name, map.angles, map.frame_width, map.frame_height
        );
        let mut inspector = Self {
            map,
            file_name: files.data.file_name.clone(),
            layer,
            assigned,
            angle: 0,
            animation: 0,
            frame: 0,
            projection: 0,
            cursor: (0, 0),
            selected: BTreeSet::new(),
            corner: None,
            half_blocks: false,
            status,
            turned: None,
            focus: None,
            body_map: None,
            show_body_map: false,
            show_composite: false,
            show_grid: false,
            skins: Vec::new(),
            skin: 0,
            skin_folders: Vec::new(),
            cards: Vec::new(),
            card: 0,
            show_evidence: false,
            asset,
        };
        // Start at a region of an overlay: it shows more than the body.
        let overlay = |region: &Region| region.source_layer.is_some_and(|source| source > layer);
        inspector.focus = inspector
            .regions()
            .iter()
            .position(overlay)
            .or(once.then_some(0));
        if !once {
            inspector.load_extras(files, &path);
        }
        Ok(inspector)
    }

    fn load_extras(&mut self, files: &Files, reference: &Path) {
        let sheet = reference.file_stem().unwrap_or_default().to_string_lossy();
        self.cards = files
            .data
            .family_cards(sheet.split('-').next().unwrap_or(""));
        let card_id = format!("{sheet}-L{}", self.layer);
        self.card = self
            .cards
            .iter()
            .position(|card| card["card_id"] == *card_id)
            .unwrap_or(0);

        let stem = self
            .file_name
            .strip_suffix(".json")
            .unwrap_or(&self.file_name);
        let name = format!("{stem}_body_map.xp");
        let body_map = Sheet::read(&files.root.join("output").join(&name)).ok();
        self.body_map = body_map.filter(|sheet| sheet.layers.len() > 2);
        if self.body_map.is_some() {
            self.show_body_map = true;
            self.status = format!("Body map loaded: {name} — press [b] to toggle");
        }

        let family = stem.split('-').next().unwrap_or("").to_owned();
        self.skin_folders = vec![resolve(files.sheets)];
        if let Some(folder) = reference
            .parent()
            .filter(|folder| **folder != self.skin_folders[0])
        {
            self.skin_folders.push(folder.to_path_buf());
        }
        let attack = format!("{family}-attack-");
        let mounted = format!("{family}-mounted-");
        let kinds: [&dyn Fn(&str) -> bool; 2] = [&|name| name.starts_with(&attack), &|name| {
            name.strip_prefix(mounted.as_str())
                .is_some_and(|rest| rest.contains("rider"))
        }];
        for folder in &self.skin_folders {
            let files = sheet_files(folder);
            for kind in kinds {
                let named = |path: &&PathBuf| {
                    path.file_name()
                        .is_some_and(|name| kind(&name.to_string_lossy()))
                };
                // A skin must have room for the cells of the map.
                let assets = files
                    .iter()
                    .filter(named)
                    .filter_map(|path| Asset::open(path).ok());
                self.skins.extend(assets.filter(|skin| {
                    skin.frames.height == self.map.frame_height
                        && skin.frames.width >= self.map.frame_width
                }));
            }
        }
        if !self.skins.is_empty() {
            let names: Vec<&str> = self
                .skins
                .iter()
                .take(3)
                .map(|skin| skin.name.as_str())
                .collect();
            self.status = format!(
                "Skins loaded ({}): {}{} — press [c] for composite",
                self.skins.len(),
                names.join(", "),
                if self.skins.len() > 3 { "…" } else { "" }
            );
        }
    }

    /// Shows screens and reads keys until the user quits.
    pub fn run(&mut self, terminal: &mut dyn Terminal) -> Result<()> {
        let failed = |error: io::Error| Error(format!("terminal: {error}"));
        terminal.write(OPEN_SCREEN).map_err(failed)?;
        let result = self.show(terminal).map_err(failed);
        terminal.write(CLOSE_SCREEN).map_err(failed)?;
        result
    }

    fn show(&mut self, terminal: &mut dyn Terminal) -> io::Result<()> {
        let mut redraw = true;
        loop {
            let now = terminal.now();
            if self
                .turned
                .is_some_and(|turned| now.saturating_sub(turned) >= AUTOPLAY)
            {
                self.angle = (self.angle + 1) % self.map.angles;
                self.turned = Some(now);
                self.selected.clear();
                self.corner = None;
            }
            if redraw || self.turned.is_some() {
                terminal.write(&self.screen(terminal.size()))?;
                redraw = false;
            }
            if let Some(key) = terminal.key(Some(POLL))? {
                if !self.handle(key, terminal.now()) {
                    return Ok(());
                }
                redraw = true;
            }
        }
    }

    fn regions(&self) -> &[Region] {
        self.regions_at(self.angle)
    }

    fn regions_at(&self, angle: usize) -> &[Region] {
        self.map.frames.get(&angle).map_or(&[], Vec::as_slice)
    }

    fn focused(&self) -> Option<&Region> {
        self.regions().get(self.focus?)
    }

    /// The tint of the region the cell belongs to.
    fn tint(&self, x: usize, y: usize) -> Option<Rgb> {
        let region = *self.assigned.get(&(self.angle, x, y))?;
        (region < self.regions().len()).then_some(TINTS[region % TINTS.len()])
    }

    fn frame_status(&self) -> String {
        format!(
            "Anim {} frame {}/{}",
            self.animation, self.frame, self.asset.frames.animations[self.animation]
        )
    }

    /// Reacts to a key; `false` ends the inspector.
    fn handle(&mut self, key: Key, now: Duration) -> bool {
        let key = match key {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            key => key,
        };
        let (width, height) = (self.map.frame_width, self.map.frame_height);
        let lengths = &self.asset.frames.animations;
        match key {
            Key::Char('q') | Key::Interrupt => return false,
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let (x, y) = self.cursor;
                self.cursor = match key {
                    Key::Up => (x, y.saturating_sub(1)),
                    Key::Down => (x, (y + 1).min(height - 1)),
                    Key::Left => (x.saturating_sub(1), y),
                    _ => ((x + 1).min(width - 1), y),
                };
                self.status.clear();
            }
            Key::Save | Key::Backspace | Key::Char('n' | 't' | '1'..='9') => {
                self.status = READ_ONLY.to_owned();
            }
            Key::Char(key @ ('a' | 'd')) => {
                let step = if key == 'd' { 1 } else { self.map.angles - 1 };
                self.angle = (self.angle + step) % self.map.angles;
                self.selected.clear();
                self.corner = None;
                self.status = format!("Angle {}", self.angle);
            }
            Key::Char(key @ ('w' | 's')) => {
                let step = if key == 's' { 1 } else { lengths.len() - 1 };
                self.animation = (self.animation + step) % lengths.len();
                self.frame = 0;
                self.status = self.frame_status();
            }
            Key::Char(key @ (',' | '.')) => {
                let length = lengths[self.animation];
                let step = if key == '.' { 1 } else { length - 1 };
                self.frame = (self.frame + step) % length;
                self.status = self.frame_status();
            }
            Key::Char('x') => {
                if !self.selected.remove(&self.cursor) {
                    self.selected.insert(self.cursor);
                }
                self.status = format!("Selection: {} cells", self.selected.len());
            }
            Key::Char('m') => self.mark_rectangle(),
            Key::Escape => {
                self.selected.clear();
                self.corner = None;
                self.status = "Selection cleared".to_owned();
            }
            Key::Char('h') => {
                self.half_blocks = !self.half_blocks;
                self.status = on_off("Half-block mode", self.half_blocks);
            }
            Key::Char('p') => {
                self.turned = if self.turned.is_none() {
                    Some(now)
                } else {
                    None
                };
                self.status = on_off("Autoplay", self.turned.is_some());
            }
            Key::Char('b') => {
                self.show_body_map = !self.show_body_map;
                self.status = on_off("Body map", self.show_body_map);
            }
            Key::Char('i') => {
                if self.cards.is_empty() {
                    self.status =
                        "No evidence cards for this family (layer_evidence_cards.jsonl)".to_owned();
                } else {
                    self.show_evidence = !self.show_evidence;
                    let on = self.show_evidence;
                    self.status = if on {
                        "Evidence ON ([ / ] browse)"
                    } else {
                        "Evidence OFF"
                    }
                    .to_owned();
                }
            }
            Key::Char(key @ ('[' | ']')) if self.show_evidence => {
                let count = self.cards.len();
                let step = if key == ']' { 1 } else { count - 1 };
                self.card = (self.card + step) % count;
                self.status = format!("Evidence {}/{count}", self.card + 1);
            }
            Key::Char('c') => {
                if self.skins.is_empty() {
                    let folders: Vec<String> = self
                        .skin_folders
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    self.status = format!(
                        "No skin XPs found (searched: {}) — composite unavailable",
                        folders.join(", ")
                    );
                } else {
                    self.show_composite = !self.show_composite;
                    self.status = if self.show_composite {
                        format!("Composite ON ({})", self.skin_name())
                    } else {
                        "Composite OFF".to_owned()
                    };
                }
            }
            Key::Char(key @ ('j' | 'k')) => {
                let count = self.skins.len();
                if count == 0 {
                    self.status = "No skin XPs loaded".to_owned();
                } else {
                    let step = if key == 'k' { 1 } else { count - 1 };
                    self.skin = (self.skin + step) % count;
                    self.status = format!("Skin: {}", self.skin_name());
                }
            }
            Key::Char('v') => {
                if self.asset.frames.projections > 1 {
                    self.projection = 1 - self.projection;
                    let name = if self.projection == 1 {
                        "rear"
                    } else {
                        "front"
                    };
                    self.status = format!("Projection: {name} (proj {})", self.projection);
                } else {
                    self.status = "Single-projection asset — no alternate view".to_owned();
                }
            }
            Key::Char(key @ ('r' | 'f')) => {
                let count = self.regions().len();
                if count == 0 {
                    self.status = "No regions at this angle".to_owned();
                } else {
                    let next = match (self.focus, key) {
                        (None, 'r') => 0,
                        (None, _) => count - 1,
                        (Some(focus), 'r') => (focus + 1) % count,
                        (Some(focus), _) => {
                            (focus as isize - 1).rem_euclid(count as isize) as usize
                        }
                    };
                    self.focus = Some(next);
                    self.status = format!("Focus: {}", self.regions()[next].name);
                }
            }
            Key::Char('e') => self.select_region(),
            Key::Char('g') => {
                if self.focus.is_none() {
                    self.status = "Focus a region first (press r), then press g".to_owned();
                } else {
                    self.show_grid = !self.show_grid;
                    self.status = if self.show_grid {
                        let name = self.focused().map_or("?", |region| &region.name);
                        format!("Region grid ON: {name} across all angles × frames")
                    } else {
                        "Region grid OFF".to_owned()
                    };
                }
            }
            _ => {}
        }
        true
    }

    /// The first call marks a corner, the second selects the cells between both.
    fn mark_rectangle(&mut self) {
        let (x, y) = self.cursor;
        let Some(corner) = self.corner.take() else {
            self.corner = Some(self.cursor);
            self.status = format!("Rect start at ({x},{y}) - move cursor and press m again");
            return;
        };
        for y in corner.1.min(y)..=corner.1.max(y) {
            self.selected
                .extend((corner.0.min(x)..=corner.0.max(x)).map(|x| (x, y)));
        }
        self.status = format!("Rect selected: {} cells", self.selected.len());
    }

    fn select_region(&mut self) {
        let Some(focus) = self.focus else {
            self.status = "Focus a region first (press r), then press e".to_owned();
            return;
        };
        self.corner = None;
        let before = self.selected.len();
        let angle = self.angle;
        let cells = self
            .assigned
            .iter()
            .filter(|((a, ..), region)| *a == angle && **region == focus);
        self.selected.extend(cells.map(|(&(_, x, y), _)| (x, y)));
        let total = self.selected.len();
        let name = self.focused().map_or("?", |region| &region.name);
        self.status = if total > before {
            format!(
                "Selected {} cells from region '{name}' ({total} total)",
                total - before
            )
        } else {
            format!("No cells to select — all {total} already in region '{name}'")
        };
    }

    fn skin_name(&self) -> &str {
        self.skins
            .get(self.skin)
            .map_or("no skin", |skin| &skin.name)
    }

    /// A cell of the shown frame in a layer of any sheet.
    fn cell_of(&self, asset: &Asset, layer: usize, x: usize, y: usize) -> Option<Cell> {
        // A skin may have fewer or shorter animations than the sheet of the map.
        let length = *asset.frames.animations.get(self.animation)?;
        if self.frame >= length {
            return None;
        }
        let (x0, y0) = asset
            .frames
            .origin(self.animation, self.frame, self.projection, self.angle);
        asset.sheet.layers[layer].get(x0 + x, y0 + y)
    }

    /// Whether the engine draws the cell of this layer.
    fn is_drawn(&self, asset: &Asset, layer: usize, x: usize, y: usize) -> Option<Cell> {
        let cell = self.cell_of(asset, layer, x, y)?;
        let key = self.cell_of(asset, 0, x, y).map(|cell| cell.bg);
        transparency(cell, key).visible.then_some(cell)
    }

    /// The cell with all layers over each other.
    fn cell(&self, x: usize, y: usize) -> Cell {
        let overlay = (self.layer + 1..self.asset.layers())
            .rev()
            .find_map(|layer| self.is_drawn(&self.asset, layer, x, y));
        overlay
            .or_else(|| self.cell_of(&self.asset, self.layer, x, y))
            .unwrap_or(Cell::BLACK)
    }

    /// The whole screen for a window; `None` rows keep every line.
    fn compose(&self, columns: usize, rows: Option<usize>) -> String {
        let sprite = boxed(&self.sprite_lines());
        let region = boxed(&self.region_only());
        let top = if self.show_evidence {
            beside(&sprite, &boxed(&self.evidence()), columns)
        } else if self.show_grid && self.focus.is_some() {
            beside(&sprite, &self.region_grid(), columns)
        } else if self.show_composite
            && let Some(skin) = self.skins.get(self.skin)
        {
            let result = boxed(&self.composite(skin));
            three(&sprite, &result, &boxed(&self.skin_lines(skin)), columns)
        } else if self.show_body_map
            && let Some(body_map) = &self.body_map
        {
            three(&self.body_map_band(body_map), &sprite, &region, columns)
        } else {
            let sheet = boxed(&self.coordinates());
            if widest(&sprite) + widest(&region) + widest(&sheet) + 4 <= columns {
                three(&sprite, &region, &sheet, columns)
            } else {
                // Keep the coordinates beside the sprite, so that they stay on the screen.
                [
                    beside(&sprite, &sheet, columns),
                    vec![String::new()],
                    region,
                ]
                .concat()
            }
        };
        let blank = || vec![String::new()];
        let mut lines = [
            self.help(),
            blank(),
            top,
            blank(),
            self.region_list(),
            blank(),
            self.status_lines(),
        ]
        .concat();
        if let Some(rows) = rows {
            lines.truncate(rows.max(1));
        }
        format!("{CLEAR}{}", lines.join("\r\n"))
    }

    fn screen(&self, (columns, rows): (usize, usize)) -> String {
        self.compose(columns, Some(rows))
    }

    /// One picture with all its lines, for a file or a pipe.
    pub fn picture(&self, columns: usize) -> String {
        self.compose(columns, None)
    }

    fn help(&self) -> Vec<String> {
        vec![
            format!(
                "Anchor review: {} -> {} layers {}-{} composed",
                plain(&self.file_name),
                plain(&self.map.reference_xp),
                self.layer,
                self.asset.layers() - 1
            ),
            "[arrows] move cursor  [a/d] angle  [w/s] anim  [,/.] frame  [x] toggle  [m] rect"
                .into(),
            "[1-9/n/Backspace] blocked in standalone  [h] half-block view".into(),
            "[r/f] cycle region focus  [g] region grid (all angles×frames)  [b] body map  \
             [p] autoplay  [i] evidence  [t] record decision"
                .into(),
            "[c] composite  [j/k] skin  [v] proj  [Ctrl+S/Ctrl+W] blocked  [q] quit".into(),
            "Workflow: [r/f] focus region -> [g] grid check -> [m] rect or [e] select-all".into(),
            "Standalone inspector is read-only: assignment, decision, batch, and save paths are \
             blocked"
                .into(),
        ]
    }

    fn status_lines(&self) -> Vec<String> {
        let (x, y) = self.cursor;
        let region = self.assigned.get(&(self.angle, x, y));
        let name = region.and_then(|&region| self.regions().get(region));
        let mut line = format!(
            "angle {}  anim {} frame {}/{}  cursor ({x},{y}) region={}  sel={}",
            self.angle,
            self.animation,
            self.frame,
            self.asset.frames.animations[self.animation],
            name.map_or("unassigned", |region| &region.name),
            self.selected.len()
        );
        if self.half_blocks {
            line.push_str("  [H-BLOCK ON]");
        }
        if self.turned.is_some() {
            line.push_str("  [PLAY]");
        }
        if self.show_composite {
            line.push_str(&format!("  [COMPOSITE: {}]", self.skin_name()));
        }
        if self.projection == 1 {
            line.push_str("  [REAR]");
        }
        if self.show_evidence {
            line.push_str(&format!(
                "  [EVIDENCE {}/{}]",
                self.card + 1,
                self.cards.len()
            ));
        }
        let status = if self.status.is_empty() {
            " "
        } else {
            &self.status
        };
        vec![line, status.to_owned()]
    }

    /// A line of text per row of the frame, with the row number in front.
    fn rows(&self, mut cell: impl FnMut(usize, usize) -> String) -> Vec<String> {
        (0..self.map.frame_height)
            .map(|y| {
                let cells: String = (0..self.map.frame_width).map(|x| cell(x, y)).collect();
                format!("{y:02}  {cells}")
            })
            .collect()
    }

    /// The frame with the tints of the regions, the cursor and the selection.
    fn sprite_lines(&self) -> Vec<String> {
        let mut out = column_numbers(self.map.frame_width, "").to_vec();
        let on_border = |x: usize, y: usize| {
            self.corner.is_some_and(|corner| {
                let (left, right) = (corner.0.min(self.cursor.0), corner.0.max(self.cursor.0));
                let (top, bottom) = (corner.1.min(self.cursor.1), corner.1.max(self.cursor.1));
                let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
                inside && (x == left || x == right || y == top || y == bottom)
            })
        };
        out.extend(self.rows(|x, y| {
            let marks = Marks {
                tint: self.tint(x, y),
                cursor: (x, y) == self.cursor,
                selected: self.selected.contains(&(x, y)),
                border: on_border(x, y),
            };
            draw(self.cell(x, y), marks)
        }));
        out
    }

    /// Only the cells of the focused region; dots elsewhere.
    fn region_only(&self) -> Vec<String> {
        let name = self.focused().map_or("(none)", |region| &region.name);
        let mut out = vec![format!("Region: {name}")];
        out.extend(self.rows(|x, y| {
            let cursor = (x, y) == self.cursor;
            let region = self.assigned.get(&(self.angle, x, y));
            if region.is_some() && region == self.focus.as_ref() {
                let cell = self.cell(x, y);
                let style = if cursor { "\x1b[1;4m" } else { "" };
                let tint = bg(self.tint(x, y).unwrap_or(GREY));
                format!("{style}{}{tint}{}{RESET}", fg(cell.fg), cp437(cell.glyph))
            } else {
                format!("\x1b[{}m.{RESET}", if cursor { "1;4" } else { "2" })
            }
        }));
        out
    }

    /// The focused region in every frame and at every angle.
    fn region_grid(&self) -> Vec<String> {
        let (Some(focus), Some(region)) = (self.focus, self.focused()) else {
            return vec!["(region index out of range)".into()];
        };
        let name = &region.name;
        let tint = bg(TINTS[focus % TINTS.len()]);
        let frames = &self.asset.frames;
        let width = self.map.frame_width;
        let angles = self.map.angles;
        let source = region
            .source_layer
            .unwrap_or(self.layer)
            .min(self.asset.layers() - 1);
        let layer = &self.asset.sheet.layers[source];
        let mut out = vec![format!(
            "Region grid: \x1b[1m{name}{RESET}  source L{source}  ({} frames × {angles} angles)",
            frames.total
        )];
        let mut head = " ".repeat(9);
        for angle in 0..angles {
            let mark = if angle == self.angle { '*' } else { ' ' };
            head.push_str(&format!("{mark}{} ", pad(&format!("ang {angle}"), width)));
        }
        out.push(head);
        // The region may have another number at another angle.
        let numbers: Vec<Option<usize>> = (0..angles)
            .map(|angle| {
                self.regions_at(angle)
                    .iter()
                    .position(|other| other.name == *name)
            })
            .collect();
        for (animation, &length) in frames.animations.iter().enumerate() {
            for frame in 0..length {
                for y in 0..self.map.frame_height {
                    let label = if y == 0 {
                        format!("a{animation}f{frame}")
                    } else {
                        String::new()
                    };
                    let mut blocks = Vec::new();
                    for (angle, number) in numbers.iter().enumerate() {
                        let shown =
                            (angle, animation, frame) == (self.angle, self.animation, self.frame);
                        let (x0, y0) = frames.origin(animation, frame, self.projection, angle);
                        let mut block = String::new();
                        for x in 0..width {
                            let owner = self.assigned.get(&(angle, x, y));
                            if owner.is_some() && owner == number.as_ref() {
                                let cell = layer.get(x0 + x, y0 + y).unwrap_or(Cell::BLACK);
                                let glyph = if cell.glyph == 0 {
                                    '·'
                                } else {
                                    cp437(cell.glyph)
                                };
                                let line = if shown { "\x1b[4m" } else { "" };
                                block.push_str(&format!(
                                    "{line}{}{tint}{glyph}{RESET}",
                                    fg(cell.fg)
                                ));
                            } else {
                                let style = if shown { "2;4" } else { "2" };
                                block.push_str(&format!("\x1b[{style}m·{RESET}"));
                            }
                        }
                        blocks.push(block);
                    }
                    out.push(format!("{label:8} {}", blocks.join(" ")));
                }
                out.push(String::new());
            }
        }
        let mut summary = "Cells:   ".to_owned();
        for (angle, number) in numbers.iter().enumerate() {
            let count = number
                .map_or(0, |number| self.region_size(angle, number))
                .to_string();
            summary.push_str(&format!(" {} ", pad(&count, width - 1)));
        }
        out.push(summary);
        out
    }

    fn region_size(&self, angle: usize, region: usize) -> usize {
        self.assigned
            .iter()
            .filter(|((a, ..), owner)| *a == angle && **owner == region)
            .count()
    }

    /// The focused region in the generated body map, all angles in a row.
    fn body_map_band(&self, body_map: &Sheet) -> Vec<String> {
        let Some(region) = self.focused() else {
            return vec!["(no region focused — press r)".into()];
        };
        let name = &region.name;
        // Bands are ordered by slot, then by name, for the regions of the first angle.
        let mut names: Vec<(usize, &str)> = Vec::new();
        for region in self.regions_at(0) {
            if !region.name.is_empty() && !names.iter().any(|(_, known)| *known == region.name) {
                let slot = SLOTS.iter().position(|slot| *slot == region.slot);
                names.push((slot.unwrap_or(SLOTS.len()), &region.name));
            }
        }
        names.sort();
        let Some(band) = names.iter().position(|(_, known)| known == name) else {
            return vec![format!(
                "(region '{name}' not found in frame 0 — body map may be stale)"
            )];
        };
        let (width, height) = (self.map.frame_width, self.map.frame_height);
        let mut out = vec![format!("Body map band {band}: {name}")];
        for y in 0..height {
            let mut row = String::new();
            for angle in 0..self.map.angles {
                let region = self
                    .regions_at(angle)
                    .iter()
                    .find(|region| region.name == *name);
                for x in 0..width {
                    if !region.is_some_and(|region| region.cells.contains(&(x, y))) {
                        row.push(' ');
                        continue;
                    }
                    let cell = body_map.layers[2].get(angle * width + x, band * height + y);
                    match cell {
                        Some(cell) if cell.bg != MAGENTA && cell.glyph != 0 => row.push_str(
                            &format!("{}{}{}{RESET}", fg(cell.fg), bg(cell.bg), cp437(cell.glyph)),
                        ),
                        _ => row.push('·'),
                    }
                }
                row.push('│');
            }
            if row.contains(|c| !matches!(c, ' ' | '│' | '·')) {
                out.push(row);
            }
        }
        out
    }

    /// Column and row in the sheet for each cell of the frame.
    fn coordinates(&self) -> Vec<String> {
        let (x0, y0) =
            self.asset
                .frames
                .origin(self.animation, self.frame, self.projection, self.angle);
        let width = self.map.frame_width;
        let numbers: Vec<String> = (0..width).map(|x| format!("{x:^5}")).collect();
        let mut out = vec![
            format!("UV map (atlas offset {x0},{y0})"),
            format!("    {}", numbers.join(" ")),
        ];
        for y in 0..self.map.frame_height {
            let cells: Vec<String> = (0..width)
                .map(|x| {
                    let place = format!("{:>2},{:<2}", x0 + x, y0 + y);
                    if (x, y) == self.cursor {
                        format!("\x1b[1;7m{place}{RESET}")
                    } else {
                        place
                    }
                })
                .collect();
            out.push(format!("{y:02}  {}", cells.join(" ")));
        }
        out
    }

    fn is_rider(&self, x: usize, y: usize) -> bool {
        let region = self.assigned.get(&(self.angle, x, y));
        region
            .and_then(|&region| self.regions().get(region))
            .is_some_and(|r| r.name == "rider")
    }

    /// The sprite with the cells of the rider taken from a skin.
    fn composite(&self, skin: &Asset) -> Vec<String> {
        let layer = 2.min(skin.layers() - 1);
        let mut out = column_numbers(self.map.frame_width, "").to_vec();
        out.extend(self.rows(|x, y| {
            let rider = self
                .is_rider(x, y)
                .then(|| self.is_drawn(skin, layer, x, y))
                .flatten();
            match rider {
                Some(cell) => draw(cell, Marks::default()),
                None => draw(
                    self.cell(x, y),
                    Marks {
                        tint: self.tint(x, y),
                        ..Marks::default()
                    },
                ),
            }
        }));
        out
    }

    fn skin_lines(&self, skin: &Asset) -> Vec<String> {
        let layer = 2.min(skin.layers() - 1);
        let mut out = vec![
            format!(
                "Skin [{}/{}]: {}",
                self.skin + 1,
                self.skins.len(),
                skin.name
            ),
            "[j] prev  [k] next".to_owned(),
        ];
        out.extend(column_numbers(self.map.frame_width, ""));
        out.extend(self.rows(|x, y| {
            let rider = self.is_rider(x, y);
            match self.is_drawn(skin, layer, x, y) {
                Some(cell) => draw(
                    cell,
                    Marks {
                        tint: rider.then_some([90, 30, 90]),
                        ..Marks::default()
                    },
                ),
                None => {
                    let shade = if rider { [40, 30, 55] } else { [18, 18, 18] };
                    format!("{}{}·{RESET}", fg([50, 40, 70]), bg(shade))
                }
            }
        }));
        out
    }

    fn region_list(&self) -> Vec<String> {
        let mut out = vec![format!("Regions at angle {}", self.angle)];
        for (index, region) in self.regions().iter().enumerate() {
            out.push(format!(
                " {}. {}  {RESET} {:12} ({} cells, {})",
                index + 1,
                bg(TINTS[index % TINTS.len()]),
                region.name,
                self.region_size(self.angle, index),
                region.confidence
            ));
        }
        let assigned = self
            .assigned
            .keys()
            .filter(|(angle, ..)| *angle == self.angle)
            .count();
        let cells = self.map.frame_width * self.map.frame_height;
        out.push(String::new());
        out.push(format!(
            "Unassigned: {} cells",
            cells.saturating_sub(assigned)
        ));
        out
    }

    /// The evidence card for a layer of this family.
    fn evidence(&self) -> Vec<String> {
        let card = &self.cards[self.card];
        let (hand, engine) = (&card["hand"], &card["engine"]);
        let (review, cells) = (&card["review"], &card["cells"]);
        let topology = &engine["frame_topology"];
        let get = |group: &Value, field: &str, missing: &str| {
            group.get(field).map_or(missing.to_owned(), python_text)
        };
        let clipped = |field: &str, width: usize| clip(&get(hand, field, ""), width);
        let role = match engine["fixed_role"].as_str() {
            Some(role) if !role.is_empty() => role.to_owned(),
            _ if engine["is_overlay"] == true => {
                format!("overlay#{}", get(engine, "overlay_ordinal", "None"))
            }
            _ => "?".to_owned(),
        };
        let swoosh = engine["swoosh_cyan_fg_detected"] == true;
        let mut out = vec![
            format!(
                "EVIDENCE [{}/{}] family={}  ([/] nav  [i] hide)",
                self.card + 1,
                self.cards.len(),
                get(card, "family", "?")
            ),
            format!(
                "card {}  L{}  ({})",
                get(card, "card_id", "?"),
                get(card, "raw_layer_index", "?"),
                get(card, "source_xp_resolution", "?")
            ),
            format!(
                "rank #{}  {}",
                get(review, "review_rank", "?"),
                get(review, "queue_class_name", "?")
            ),
            String::new(),
            format!(
                "STATUS {}   pre_source={}",
                get(hand, "status", "?"),
                clipped("pre_source", 24)
            ),
            format!("label  {}", clipped("corrected_label", 56)),
            format!("note   {}", clipped("note", 56)),
            format!("guess  {}", clipped("pre_guess", 48)),
        ];
        if let Some(from) = hand["auto_propagated_from"]
            .as_str()
            .filter(|from| !from.is_empty())
        {
            out.push(format!(
                "propagated<-{from} ({})",
                clipped("auto_propagation_kind", 20)
            ));
        }
        let glyphs: Vec<Value> = cells["visible_glyph_set"]
            .as_array()
            .into_iter()
            .flatten()
            .take(10)
            .cloned()
            .collect();
        let matches = |field: &str| card["glyph_similarity"][field].as_u64().unwrap_or(0);
        out.extend([
            String::new(),
            format!(
                "ENGINE {role}{}",
                if swoosh { "  SWOOSH(cyan)" } else { "" }
            ),
            format!(
                "  layers={} angles={} anims={} fr/ang={}",
                get(engine, "family_layer_count", "?"),
                get(topology, "angles", "?"),
                get(topology, "anims", "?"),
                get(topology, "frames_per_angle", "?")
            ),
            format!(
                "GLYPH  {} cells  set={}",
                get(cells, "glyph_count", "?"),
                python_text(&Value::Array(glyphs))
            ),
            format!(
                "MATCH  exact={} near={}",
                matches("exact_matches"),
                matches("near_matches")
            ),
            String::new(),
            clip(&format!("why: {}", get(review, "rationale", "")), 60),
            String::new(),
            "DECISION = none recorded  ([t] record draft)".to_owned(),
        ]);
        out
    }
}

fn on_off(what: &str, on: bool) -> String {
    format!("{what} {}", if on { "ON" } else { "OFF" })
}

/// One line of text of at most this many characters.
fn clip(text: &str, width: usize) -> String {
    let line = plain(text).replace(['\n', '\r'], " ");
    let line = line.trim();
    if line.chars().count() <= width {
        return line.to_owned();
    }
    line.chars().take(width - 1).chain(['…']).collect()
}

/// Three blocks side by side, or the third below when the window is too narrow.
fn three(left: &[String], middle: &[String], right: &[String], columns: usize) -> Vec<String> {
    let (first, second) = (widest(left), widest(middle));
    if first + 2 + second + 2 + widest(right) > columns {
        return [
            beside(left, middle, columns),
            vec![String::new()],
            right.to_vec(),
        ]
        .concat();
    }
    (0..left.len().max(middle.len()).max(right.len()))
        .map(|row| {
            let line = |block: &[String]| block.get(row).cloned().unwrap_or_default();
            let text = format!(
                "{}  {}  {}",
                pad(&line(left), first),
                pad(&line(middle), second),
                line(right)
            );
            text.trim_end().to_owned()
        })
        .collect()
}
