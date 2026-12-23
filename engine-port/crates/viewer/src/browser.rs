//! The browser for raw layers, and the exact dump of cells as JSON.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;

use crate::semantic::{self, Guess, Region, Selection};
use crate::sheet::{Cell, Sheet};
use crate::terminal::{CLEAR, CLOSE_SCREEN, Key, OPEN_SCREEN, Terminal};
use crate::text::{RESET, bg, cp437, fg, pad, widest};
use crate::{Error, Result, fail, shown_path};

/// How long a loop waits for a key before it draws again.
pub const POLL: Duration = Duration::from_millis(50);

/// The frames of a sheet, read the way the game reads them.
#[derive(Debug, Clone)]
pub struct Frames {
    pub angles: usize,
    pub projections: usize,
    pub animations: Vec<usize>,
    /// Frames of all animations.
    pub total: usize,
    /// Frames in a row of the sheet, reflections included.
    pub columns: usize,
    pub width: usize,
    pub height: usize,
}

impl Frames {
    /// `None` when the sheet is no sprite: too few layers, or numbers that do not fit its size.
    pub fn of(sheet: &Sheet) -> Option<Self> {
        let visual = sheet.layers.get(2)?;
        let atlas = sheet.atlas()?;
        let animations = if atlas.animations.is_empty() {
            vec![1]
        } else {
            atlas.animations
        };
        let total: usize = animations.iter().sum();
        let columns = atlas.projections * total;
        let fits =
            visual.width.is_multiple_of(columns) && visual.height.is_multiple_of(atlas.angles);
        fits.then(|| Self {
            angles: atlas.angles,
            projections: atlas.projections,
            total,
            columns,
            width: visual.width / columns,
            height: visual.height / atlas.angles,
            animations,
        })
    }

    /// Where a frame begins in the sheet: column and row.
    pub fn origin(
        &self,
        animation: usize,
        frame: usize,
        projection: usize,
        angle: usize,
    ) -> (usize, usize) {
        let before: usize = self.animations[..animation].iter().sum();
        let shift = if self.projections > 1 {
            projection * self.total
        } else {
            0
        };
        let index = before + frame + shift + angle * self.columns;
        (
            index % self.columns * self.width,
            index / self.columns * self.height,
        )
    }
}

/// A sheet opened from a file.
#[derive(Debug, Clone)]
pub struct Asset {
    pub path: PathBuf,
    pub name: String,
    pub frames: Frames,
    pub sheet: Rc<Sheet>,
    pub sprite_type: &'static str,
}

impl Asset {
    pub fn open(path: &Path) -> Result<Self> {
        let sheet = Sheet::read(path)?;
        let Some(frames) = Frames::of(&sheet) else {
            fail!("{} is not a valid browsable XP sprite", path.display());
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            path: path.to_path_buf(),
            sprite_type: sprite_type(&name),
            name,
            frames,
            sheet: Rc::new(sheet),
        })
    }

    pub fn layers(&self) -> usize {
        self.sheet.layers.len()
    }
}

fn sprite_type(name: &str) -> &'static str {
    let name = name.to_lowercase();
    if name.starts_with("wolack") || name.contains("attack") {
        "attack"
    } else if name.starts_with("plydie-") || name.contains("death") || name.contains("corpse") {
        "plydie"
    } else if name.starts_with("wolfie") {
        "wolfie"
    } else if name.starts_with("bigbee") {
        "bigbee"
    } else {
        "player"
    }
}

/// The .xp files of a folder by name.
pub fn sheet_files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("xp"))
        })
        .collect();
    files.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
    });
    files
}

/// Finds a sheet by its path or by its name in the folder.
pub fn find_asset(sprite: &str, folder: &Path) -> Result<Asset> {
    let near = folder.join(sprite);
    let path = if near.is_file() {
        near
    } else {
        PathBuf::from(sprite)
    };
    if !path.is_file() {
        fail!("sprite '{sprite}' not found in {}", folder.display());
    }
    Asset::open(&crate::resolve(&path))
}

pub fn draw_cell(cell: Cell, selected: bool) -> String {
    let invert = if selected { "\x1b[7m" } else { "" };
    format!(
        "{}{}{invert}{}{RESET}",
        fg(cell.fg),
        bg(cell.bg),
        cp437(cell.glyph)
    )
}

/// The two lines above a frame that number its columns.
pub fn column_numbers(width: usize, gap: &str) -> [String; 2] {
    let line = |digit: fn(usize) -> String| {
        format!(
            "    {}",
            (0..width).map(digit).collect::<Vec<_>>().join(gap)
        )
    };
    [
        line(|x| {
            if x < 10 {
                " ".into()
            } else {
                (x / 10 % 10).to_string()
            }
        }),
        line(|x| (x % 10).to_string()),
    ]
}

pub fn boxed(lines: &[String]) -> Vec<String> {
    let inner = widest(lines);
    let border = format!("+{}+", "-".repeat(inner + 2));
    let mut out = vec![border.clone()];
    out.extend(lines.iter().map(|line| format!("| {} |", pad(line, inner))));
    out.push(border);
    out
}

/// Two blocks side by side, or one below the other when the window is too narrow.
pub fn beside(left: &[String], right: &[String], terminal_columns: usize) -> Vec<String> {
    let columns = widest(left);
    if columns + 2 + widest(right) > terminal_columns {
        return [left, &[String::new()], right].concat();
    }
    (0..left.len().max(right.len()))
        .map(|row| {
            let left = left.get(row).map_or("", |line| line);
            let right = right.get(row).map_or("", |line| line);
            format!("{}  {right}", pad(left, columns))
                .trim_end()
                .to_owned()
        })
        .collect()
}

struct State {
    animation: usize,
    frame: usize,
    yaw: f64,
    /// Ticks: hold the first frame, per frame forward, hold the last, per frame back.
    timing: [usize; 4],
    autoplay: bool,
    status: String,
}

impl State {
    fn new(frames: &Frames, status: String) -> Self {
        let moving = frames.animations.len() > 1;
        Self {
            animation: usize::from(moving),
            frame: 0,
            yaw: 0.0,
            timing: if moving { [0, 4, 0, 0] } else { [20, 2, 10, 4] },
            autoplay: true,
            status,
        }
    }

    fn degrees(&self) -> usize {
        self.yaw as usize % 360
    }

    /// Angle and frame shown at this tick.
    fn select(&self, frames: &Frames, tick: usize) -> (usize, usize) {
        let length = frames.animations[self.animation];
        let [first, forward, last, back] = if self.autoplay { self.timing } else { [0; 4] };
        let cycle = first + forward * length + last + back * length;
        let frame = if cycle == 0 {
            self.frame % length
        } else {
            let mut time = tick % cycle;
            if time < first {
                0
            } else if time < first + forward * length {
                (time - first) / forward
            } else if time < first + forward * length + last {
                length - 1
            } else {
                time -= first + forward * length + last;
                length - 1 - time / back
            }
        };
        let angle = (self.yaw * frames.angles as f64 / 360.0 + 0.5) as usize % frames.angles;
        (angle, frame)
    }
}

/// The browser for all sheets of a folder.
pub struct Browser {
    root: PathBuf,
    files: Vec<PathBuf>,
    opened: HashMap<usize, Asset>,
    index: usize,
    asset: Asset,
    state: State,
    layer: usize,
    region: usize,
    grid: bool,
    scroll: usize,
}

impl Browser {
    /// Runs the browser. The error says that the folder has no sprites.
    pub fn run(folder: &Path, root: &Path, terminal: &mut dyn Terminal) -> Result<()> {
        let failed = |error: io::Error| Error(format!("terminal: {error}"));
        terminal.write(OPEN_SCREEN).map_err(failed)?;
        let result =
            Self::load(folder, root, terminal).and_then(|mut browser| browser.show(terminal));
        terminal.write(CLOSE_SCREEN).map_err(failed)?;
        result
    }

    fn load(folder: &Path, root: &Path, terminal: &mut dyn Terminal) -> Result<Self> {
        let failed = |error: io::Error| Error(format!("terminal: {error}"));
        let candidates = sheet_files(folder);
        let mut files = Vec::new();
        let mut drawn = Duration::ZERO;
        if !candidates.is_empty() {
            let screen = loading("Scanning XP sheets", 0, candidates.len(), 0, "");
            terminal.write(&screen).map_err(failed)?;
        }
        for (index, path) in candidates.iter().enumerate() {
            if Asset::open(path).is_ok() {
                files.push(path.clone());
            }
            let now = terminal.now();
            if index + 1 == candidates.len()
                || now.saturating_sub(drawn) >= Duration::from_millis(40)
            {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let screen = loading(
                    "Scanning XP sheets",
                    index + 1,
                    candidates.len(),
                    files.len(),
                    &name,
                );
                terminal.write(&screen).map_err(failed)?;
                drawn = now;
            }
        }
        let Some(first) = files.first() else {
            fail!("no valid .xp sprites found");
        };
        let asset = Asset::open(first)?;
        let screen = loading(
            "Loading first raw-layer asset",
            1,
            1,
            files.len(),
            &asset.name,
        );
        terminal.write(&screen).map_err(failed)?;
        Ok(Self {
            root: root.to_path_buf(),
            files,
            opened: HashMap::new(),
            index: 0,
            state: State::new(&asset.frames, asset.sprite_type.to_owned()),
            layer: 2.min(asset.layers() - 1),
            asset,
            region: 0,
            grid: false,
            scroll: 0,
        })
    }

    fn show(&mut self, terminal: &mut dyn Terminal) -> Result<()> {
        let failed = |error: io::Error| Error(format!("terminal: {error}"));
        let mut redraw = true;
        loop {
            if redraw || self.state.autoplay {
                let tick = (terminal.now().as_micros() >> 14) as usize;
                let screen = self.screen(terminal.size(), tick);
                terminal.write(&screen).map_err(failed)?;
                redraw = false;
            }
            if let Some(key) = terminal.key(Some(POLL)).map_err(failed)? {
                if !self.handle(key)? {
                    return Ok(());
                }
                redraw = true;
            }
        }
    }

    fn open(&mut self, step: isize) -> Result<()> {
        let count = self.files.len() as isize;
        self.index = (self.index as isize + step).rem_euclid(count) as usize;
        self.asset = match self.opened.get(&self.index) {
            Some(asset) => asset.clone(),
            None => Asset::open(&self.files[self.index])?,
        };
        self.opened.insert(self.index, self.asset.clone());
        self.state = State::new(&self.asset.frames, shown_path(&self.asset.path, &self.root));
        self.layer = 2.min(self.asset.layers() - 1);
        self.scroll = 0;
        Ok(())
    }

    fn regions(&self) -> Vec<Region> {
        semantic::regions(self.asset.frames.width, self.asset.frames.height)
    }

    /// Reacts to a key; `false` ends the browser.
    fn handle(&mut self, key: Key) -> Result<bool> {
        let key = match key {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            key => key,
        };
        let lengths = &self.asset.frames.animations;
        match key {
            Key::Char('q') | Key::Escape | Key::Interrupt => return Ok(false),
            Key::Left => self.open(-1)?,
            Key::Right => self.open(1)?,
            Key::Char('j') => self.open(-10)?,
            Key::Char('k') => self.open(10)?,
            Key::Char('[') | Key::PageUp => self.scroll_to(self.scroll.saturating_sub(5)),
            Key::Char(']') | Key::PageDown => self.scroll_to(self.scroll + 5),
            Key::Char(key @ ('z' | 'x')) => {
                let count = self.asset.layers();
                let step = if key == 'x' { 1 } else { count - 1 };
                self.layer = (self.layer + step) % count;
                self.state.status = format!("layer {}", self.layer);
                self.scroll = 0;
            }
            Key::Char(key @ ('r' | 'f')) => {
                let regions = self.regions();
                let step = if key == 'f' { 1 } else { regions.len() - 1 };
                self.region = (self.region + step) % regions.len();
                self.state.status = regions[self.region].name.to_owned();
                self.scroll = 0;
            }
            Key::Char('g') => {
                self.grid = !self.grid;
                self.state.status = if self.grid { "grid on" } else { "grid off" }.to_owned();
            }
            Key::Char('a' | 'd') | Key::Up | Key::Down => {
                let step = 360.0 / self.asset.frames.angles as f64;
                let back = matches!(key, Key::Char('a') | Key::Up);
                let yaw = if back {
                    self.state.yaw - step
                } else {
                    self.state.yaw + step
                };
                self.state.yaw = yaw.rem_euclid(360.0);
                self.state.status = format!("angle step: yaw {}", self.state.degrees());
                self.scroll = 0;
            }
            Key::Char(key @ ('w' | 's')) => {
                let step = if key == 's' { 1 } else { lengths.len() - 1 };
                self.state.animation = (self.state.animation + step) % lengths.len();
                self.state.frame = 0;
                self.state.status = format!("anim {}", self.state.animation + 1);
                self.scroll = 0;
            }
            Key::Char(key @ (',' | '.')) => {
                let length = lengths[self.state.animation];
                let step = if key == '.' { 1 } else { length - 1 };
                self.state.autoplay = false;
                self.state.frame = (self.state.frame + step) % length;
                self.state.status = format!("frame {}", self.state.frame + 1);
                self.scroll = 0;
            }
            Key::Char(' ') => {
                self.state.autoplay = !self.state.autoplay;
                let on = self.state.autoplay;
                self.state.status = if on { "autoplay on" } else { "autoplay off" }.to_owned();
                self.scroll = 0;
            }
            _ => {}
        }
        Ok(true)
    }

    fn scroll_to(&mut self, scroll: usize) {
        self.scroll = scroll;
        self.state.status = format!("panel scroll {scroll}");
    }

    fn screen(&self, (columns, rows): (usize, usize), tick: usize) -> String {
        let (angle, frame) = self.state.select(&self.asset.frames, tick);
        let picture = boxed(&self.frame_lines(angle, frame));
        let mut panel = self.guess_lines(angle, frame);
        panel.push(String::new());
        panel.extend(self.region_lines());
        panel.push(String::new());
        panel.extend(self.list_lines());

        let head = |scroll, end| self.summary(angle, frame, scroll, end);
        let head_rows = head(0, 0).len();
        let side_by_side = widest(&picture) + 2 + widest(&panel) <= columns;
        let used = if side_by_side {
            head_rows + 1
        } else {
            head_rows + picture.len() + 2
        };
        let room = rows.saturating_sub(used);
        // Without room the panel can scroll through all its lines.
        let (scroll, end) = if room == 0 {
            let first = self.scroll.min(panel.len().saturating_sub(1));
            (if side_by_side { self.scroll } else { first }, panel.len())
        } else {
            let end = panel.len().saturating_sub(room);
            (self.scroll.min(end), end)
        };
        let shown = &panel[scroll.min(panel.len())..panel.len().min(scroll + room)];
        let mut out = head(scroll, end);
        out.push(String::new());
        if side_by_side {
            out.extend(beside_if_filled(&picture, shown, columns));
        } else {
            out.extend(picture);
            out.push(String::new());
            out.extend_from_slice(shown);
        }
        out.truncate(rows.max(1));
        format!("{CLEAR}{}", out.join("\r\n"))
    }

    /// The cells of the frame with row and column numbers.
    fn frame_lines(&self, angle: usize, frame: usize) -> Vec<String> {
        let Frames { width, height, .. } = self.asset.frames;
        let region = self.regions()[self.region];
        let cells = self.cells(angle, frame);
        let gap = if self.grid { " " } else { "" };
        let mut out = column_numbers(width, gap).to_vec();
        let separator = format!("   +{}+", vec!["-"; width].join("+"));
        if self.grid {
            out.push(separator.clone());
        }
        for y in 0..height {
            let row: Vec<String> = (0..width)
                .map(|x| {
                    let selected = (region.rows.0..=region.rows.1).contains(&y)
                        && (region.cols.0..=region.cols.1).contains(&x);
                    draw_cell(cells[y * width + x], selected)
                })
                .collect();
            if self.grid {
                out.push(format!("{y:02}|{}|", row.join("|")));
                out.push(separator.clone());
            } else {
                out.push(format!("{y:02}  {}", row.concat()));
            }
        }
        out
    }

    fn cells(&self, angle: usize, frame: usize) -> Vec<Cell> {
        let frames = &self.asset.frames;
        let (x0, y0) = frames.origin(self.state.animation, frame, 0, angle);
        let layer = &self.asset.sheet.layers[self.layer];
        (0..frames.width * frames.height)
            .map(|index| {
                let (x, y) = (index % frames.width, index / frames.width);
                layer.get(x0 + x, y0 + y).unwrap_or(Cell::BLACK)
            })
            .collect()
    }

    fn guess_lines(&self, angle: usize, frame: usize) -> Vec<String> {
        let Frames { width, height, .. } = self.asset.frames;
        let Region {
            name, rows, cols, ..
        } = self.regions()[self.region];
        let all = self.cells(angle, frame);
        let mut cells = Vec::new();
        for y in rows.0..=rows.1 {
            for x in cols.0..=cols.1 {
                cells.push((all[y * width + x], None));
            }
        }
        let selection = Selection {
            sprite_type: self.asset.sprite_type,
            frame,
            angle,
            frame_size: (width, height),
            rows,
            cols,
        };
        let guess = semantic::identify(&cells, selection, Some(name));
        let selected = format!("rows {}-{}  cols {}-{}", rows.0, rows.1, cols.0, cols.1);
        let table = [
            ("selected_cells", selected),
            ("semantic_id", guess.semantic_id),
            ("semantic_bits", guess.semantic_bits.join(", ")),
            ("body_part", guess.body_part),
            ("body_group", guess.body_group),
            ("direction", guess.direction.to_owned()),
            ("frame_role", guess.frame_role.to_owned()),
            ("equipment", guess.equipment.to_owned()),
            ("anim_state", guess.anim_state.to_owned()),
            ("confidence", format!("{:?}", guess.confidence)),
            (
                "transparent_ratio",
                format!("{:.3}", guess.stats.transparent_ratio),
            ),
            ("dominant_color", guess.stats.dominant_color),
            ("dominant_glyph", guess.stats.dominant_glyph),
        ];
        let mut out = vec![
            "Semantic dictionary".to_owned(),
            format!("selected region  {name}"),
        ];
        out.extend(
            table
                .iter()
                .map(|(key, value)| format!("{key:17}  {value}")),
        );
        out
    }

    fn region_lines(&self) -> Vec<String> {
        let mut out = vec!["Region atlas".to_owned()];
        for (index, region) in self.regions().iter().enumerate() {
            let mark = if index == self.region { '>' } else { ' ' };
            out.push(format!(
                "{mark} {:12} rows {}-{}  cols {}-{}",
                region.name, region.rows.0, region.rows.1, region.cols.0, region.cols.1
            ));
        }
        out
    }

    fn list_lines(&self) -> Vec<String> {
        let count = self.files.len();
        let mut out = vec![format!("Assets 1-{count} of {count}")];
        for (index, path) in self.files.iter().enumerate() {
            let mark = if index == self.index { '>' } else { ' ' };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            out.push(format!(
                "{mark} {:03} {name}  {}",
                index + 1,
                shown_path(path, &self.root)
            ));
        }
        out
    }

    fn summary(&self, angle: usize, frame: usize, scroll: usize, end: usize) -> Vec<String> {
        let Asset {
            name,
            path,
            frames,
            sprite_type,
            ..
        } = &self.asset;
        let role = match self.layer {
            0 => "metadata".to_owned(),
            layer => format!("raw layer {layer}"),
        };
        let status = if self.state.status.is_empty() {
            " "
        } else {
            &self.state.status
        };
        vec![
            "Raw XP layer inspector".to_owned(),
            format!("{name}  {}", shown_path(path, &self.root)),
            format!("sprite_type  {sprite_type}"),
            format!(
                "layer {}/{} ({role})  anim {}/{}  frame {}/{}  angle {}/{}  yaw {}",
                self.layer,
                self.asset.layers() - 1,
                self.state.animation + 1,
                frames.animations.len(),
                frame + 1,
                frames.animations[self.state.animation],
                angle + 1,
                frames.angles,
                self.state.degrees()
            ),
            "[q] quit  [←/→] sprite  [a/d] angle  [w/s] anim  [,/.] frame".to_owned(),
            "[space] autoplay  [j/k] +/-10  [z/x] layer  [r/f] region".to_owned(),
            format!("[[/]] scroll text  [PgUp/PgDn] scroll text  [g] grid  panel {scroll}/{end}"),
            status.to_owned(),
        ]
    }
}

fn beside_if_filled(left: &[String], right: &[String], columns: usize) -> Vec<String> {
    if right.is_empty() {
        left.to_vec()
    } else {
        beside(left, right, columns)
    }
}

fn loading(stage: &str, current: usize, total: usize, valid: usize, name: &str) -> String {
    const WIDTH: usize = 28;
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let progress = current as f64 / total.max(1) as f64;
    let filled = ((progress * WIDTH as f64).round_ties_even() as usize).clamp(1, WIDTH);
    let bar = BARS[((progress * 8.0) as usize).min(7)];
    let mut lines = vec![
        "Raw XP layer inspector".to_owned(),
        String::new(),
        format!("{stage}..."),
        format!(
            "{}{}",
            "▁".repeat(WIDTH - filled),
            bar.to_string().repeat(filled)
        ),
        format!("scanned {current}/{total}  valid {valid}"),
    ];
    if !name.is_empty() {
        lines.push(format!("last: {name}"));
    }
    format!("{CLEAR}{}", lines.join("\r\n"))
}

/// Which cells the dump shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct DumpRequest {
    pub layer: usize,
    pub animation: usize,
    pub frame: usize,
    pub angle: usize,
    /// First and last row, first and last column; all or none are given.
    pub bounds: [Option<usize>; 4],
}

#[derive(Serialize)]
struct Dump<'a> {
    source_asset: &'a str,
    source_path: String,
    sprite_type: &'a str,
    layer_index: usize,
    anim_index: usize,
    anim_length: usize,
    frame_idx: usize,
    angle: usize,
    frame_w: usize,
    frame_h: usize,
    sheet_row_origin: usize,
    sheet_col_origin: usize,
    selection_mode: &'static str,
    selection_bounds: Bounds,
    cells: Vec<DumpCell<'a>>,
    frame_preview_rows: Vec<String>,
    selection_semantic_guess: Guess,
}

#[derive(Clone, Copy, Serialize)]
struct Bounds {
    row_lo: usize,
    row_hi: usize,
    col_lo: usize,
    col_hi: usize,
}

#[derive(Serialize)]
struct DumpCell<'a> {
    source_asset: &'a str,
    layer_index: usize,
    anim_index: usize,
    frame_idx: usize,
    angle: usize,
    local_row: usize,
    local_col: usize,
    sheet_row: usize,
    sheet_col: usize,
    glyph_id: u32,
    glyph_char: char,
    fg_rgb: [u8; 3],
    bg_rgb: [u8; 3],
    layer0_key_rgb: [u8; 3],
    bg_matches_layer0_key: bool,
    fg_matches_layer0_key: bool,
    engine_bg_transparent: bool,
    engine_fg_transparent: bool,
    engine_visible: bool,
    semantic_region_guess: &'static str,
}

/// The character in the dump. Unlike on the screen, control characters stay what they are.
fn dump_char(glyph: u32) -> char {
    match glyph & 0xff {
        0 if glyph != 0 => '\0',
        control @ (1..=31 | 127) => char::from(control as u8),
        _ => cp437(glyph),
    }
}

fn check_bounds(bounds: [Option<usize>; 4], width: usize, height: usize) -> Result<Bounds> {
    if bounds.iter().all(Option::is_none) {
        return Ok(Bounds {
            row_lo: 0,
            row_hi: height - 1,
            col_lo: 0,
            col_hi: width - 1,
        });
    }
    let [Some(row_lo), Some(row_hi), Some(col_lo), Some(col_hi)] = bounds else {
        fail!("row/col bounds require all of --row-lo --row-hi --col-lo --col-hi");
    };
    if row_lo > row_hi {
        fail!("row_lo {row_lo} exceeds row_hi {row_hi}");
    }
    if col_lo > col_hi {
        fail!("col_lo {col_lo} exceeds col_hi {col_hi}");
    }
    if row_hi >= height {
        fail!("row_hi {row_hi} out of range for frame height {height}");
    }
    if col_hi >= width {
        fail!("col_hi {col_hi} out of range for frame width {width}");
    }
    Ok(Bounds {
        row_lo,
        row_hi,
        col_lo,
        col_hi,
    })
}

/// The cells of one frame of one layer as JSON.
pub fn dump(asset: &Asset, request: DumpRequest) -> Result<String> {
    let DumpRequest {
        layer,
        animation,
        frame,
        angle,
        bounds,
    } = request;
    let frames = &asset.frames;
    if layer >= asset.layers() {
        fail!(
            "layer_index {layer} out of range for asset with {} layers",
            asset.layers()
        );
    }
    let Some(&length) = frames.animations.get(animation) else {
        let count = frames.animations.len();
        fail!("anim_index {animation} out of range for asset with {count} animation groups");
    };
    if frame >= length {
        fail!("frame_idx {frame} out of range for anim {animation} with {length} frames");
    }
    if angle >= frames.angles {
        fail!(
            "angle {angle} out of range for asset with {} angles",
            frames.angles
        );
    }
    let (width, height) = (frames.width, frames.height);
    let bounds = check_bounds(bounds, width, height)?;
    let (x0, y0) = frames.origin(animation, frame, 0, angle);
    let cell_at = |layer: usize, x: usize, y: usize| {
        asset.sheet.layers[layer]
            .get(x0 + x, y0 + y)
            .unwrap_or(Cell::BLACK)
    };
    let regions = semantic::regions(width, height);
    let mut cells = Vec::new();
    let mut selected = Vec::new();
    for y in bounds.row_lo..=bounds.row_hi {
        for x in bounds.col_lo..=bounds.col_hi {
            let cell = cell_at(layer, x, y);
            let key = cell_at(0, x, y).bg;
            let flags = semantic::transparency(cell, Some(key));
            selected.push((cell, Some(key)));
            cells.push(DumpCell {
                source_asset: &asset.name,
                layer_index: layer,
                anim_index: animation,
                frame_idx: frame,
                angle,
                local_row: y,
                local_col: x,
                sheet_row: y0 + y,
                sheet_col: x0 + x,
                glyph_id: cell.glyph,
                glyph_char: dump_char(cell.glyph),
                fg_rgb: cell.fg,
                bg_rgb: cell.bg,
                layer0_key_rgb: key,
                bg_matches_layer0_key: flags.bg_is_key,
                fg_matches_layer0_key: flags.fg_is_key,
                engine_bg_transparent: flags.bg,
                engine_fg_transparent: flags.fg,
                engine_visible: flags.visible,
                semantic_region_guess: semantic::region_at(&regions, y, x),
            });
        }
    }
    let selection = Selection {
        sprite_type: asset.sprite_type,
        frame,
        angle,
        frame_size: (width, height),
        rows: (bounds.row_lo, bounds.row_hi),
        cols: (bounds.col_lo, bounds.col_hi),
    };
    let whole = cells.len() == width * height;
    let dump = Dump {
        source_asset: &asset.name,
        source_path: asset.path.to_string_lossy().into_owned(),
        sprite_type: asset.sprite_type,
        layer_index: layer,
        anim_index: animation,
        anim_length: length,
        frame_idx: frame,
        angle,
        frame_w: width,
        frame_h: height,
        sheet_row_origin: y0,
        sheet_col_origin: x0,
        selection_mode: if whole { "frame" } else { "rect" },
        selection_bounds: bounds,
        cells,
        frame_preview_rows: (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| dump_char(cell_at(layer, x, y).glyph))
                    .collect()
            })
            .collect(),
        selection_semantic_guess: semantic::identify(&selected, selection, None),
    };
    let json = serde_json::to_string_pretty(&dump)
        .map_err(|error| Error(format!("cannot write JSON: {error}")))?;
    Ok(ascii(&json))
}

/// JSON with every character beyond ASCII as an escape.
fn ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}
