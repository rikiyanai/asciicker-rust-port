//! The Source Layer Contract Viewer: its state, its keys and its screens.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::contract::{Contract, Custom, Layer, RoleGrid, key_stem};
use crate::ledger::frame_size;
use crate::sheet::{Cell, Layer as SheetLayer, Sheet, file_sha256};
use crate::terminal::{CLEAR, Key, Terminal};
use crate::text::{RESET, bg, columns, cp437, fg, pad, python, quoted, thousands, widest, width};
use crate::{Error, Result, fail};

const AUTOPLAY: Duration = Duration::from_millis(400);
const TOKENS: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// How a sheet came into the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Part of the reviewed corpus.
    Reviewed,
    /// Made for this project; the number of its entry in [`Custom::sheets`].
    Custom(usize),
    /// Named by no contract.
    Unknown,
    /// Layers of several sheets, named by a microscope packet.
    Group,
}

struct Entry {
    name: String,
    origin: Origin,
    layers: Vec<Layer>,
}

/// Raw cell dumps of a group of layers (`--group`).
pub struct Microscope {
    name: String,
    keys: Vec<String>,
    cards: HashMap<String, Map<String, Value>>,
    engine_refs: EngineRefs,
}

#[derive(Default, Deserialize)]
struct EngineRefs {
    #[serde(default)]
    upstream_engine_ref: Map<String, Value>,
    #[serde(default)]
    local_engine_correspondence: Map<String, Value>,
}

impl Microscope {
    pub fn read(path: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct Packet {
            #[serde(default)]
            authority: Value,
            group_name: Option<String>,
            #[serde(default)]
            cards: Vec<Map<String, Value>>,
            #[serde(default)]
            engine_refs: EngineRefs,
        }
        let bytes = std::fs::read(path)
            .map_err(|_| Error(format!("missing microscope packet: {}", path.display())))?;
        let packet: Packet = serde_json::from_slice(&bytes).map_err(|error| {
            Error(format!(
                "malformed microscope packet {}: {error}",
                path.display()
            ))
        })?;
        if !matches!(packet.authority, Value::Null | Value::Bool(false)) {
            fail!(
                "microscope packet claims authority (must be false): {}",
                path.display()
            );
        }
        let mut keys = Vec::new();
        let mut cards = HashMap::new();
        for card in packet.cards {
            let key = card
                .get("source_key")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if cards.insert(key.clone(), card).is_none() {
                keys.push(key);
            }
        }
        keys.sort_by_key(|key| {
            key.rsplit_once("-L")
                .and_then(|(_, n)| n.parse::<usize>().ok())
        });
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned());
        Ok(Self {
            name: packet.group_name.or(stem).unwrap_or_default(),
            keys,
            cards,
            engine_refs: packet.engine_refs,
        })
    }
}

/// What the command line asks for.
#[derive(Default)]
pub struct Options {
    /// Name of the sheet, or path of an .xp file; empty for the first sheet.
    pub sheet: String,
    pub source_key: String,
    pub group: Option<Microscope>,
    /// Proposed roles for the cells of one layer.
    pub preview: Option<(String, RoleGrid)>,
    pub stack: bool,
    pub compact: bool,
    pub unhighlighted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Autoplay {
    Frames,
    Angles,
}

pub struct Viewer {
    contract: Contract,
    root: PathBuf,
    sheets_folder: PathBuf,
    entries: Vec<Entry>,
    microscope: Option<Microscope>,
    preview: Option<(String, RoleGrid)>,
    sheets: HashMap<PathBuf, Rc<Sheet>>,
    entry: usize,
    layer: usize,
    angle: usize,
    frame: usize,
    projection: usize,
    autoplay: bool,
    autoplay_axis: Autoplay,
    role_focus: Option<String>,
    stack: bool,
    grid: bool,
    compact: bool,
    highlight: bool,
    hidden: BTreeSet<String>,
}

/// The frames of a layer.
struct Layout {
    animations: Vec<usize>,
    projections: usize,
    /// Frames of all animations, without the reflection.
    frames: usize,
    columns: usize,
    rows: usize,
}

impl Layout {
    fn new(sheet: &Sheet, layer: &SheetLayer, (width, height): (usize, usize)) -> Self {
        let atlas = sheet.atlas();
        let (animations, projections) = atlas.map_or((Vec::new(), 1), |atlas| {
            (atlas.animations, atlas.projections)
        });
        Self {
            frames: animations.iter().sum::<usize>().max(1),
            animations,
            projections,
            columns: (layer.width / width).max(1),
            rows: (layer.height / height).max(1),
        }
    }

    /// Whether the numbers in layer 0 agree with the size of the sheet.
    fn is_valid(&self) -> bool {
        self.frames * self.projections == self.columns
    }

    fn column(&self, projection: usize, frame: usize) -> usize {
        projection.min(self.projections - 1) * self.frames + frame.min(self.frames - 1)
    }
}

type Grid = Vec<Vec<Cell>>;
type Mask = Vec<Vec<bool>>;

/// The cells of one frame.
fn cut(layer: &SheetLayer, (width, height): (usize, usize), angle: usize, column: usize) -> Grid {
    let rows = (layer.height / height).max(1);
    let columns = (layer.width / width).max(1);
    let (y0, x0) = (
        angle.min(rows - 1) * height,
        column.min(columns - 1) * width,
    );
    (y0..(y0 + height).min(layer.height))
        .map(|y| {
            (x0..(x0 + width).min(layer.width))
                .map(|x| layer.cell(x, y))
                .collect()
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
struct Look<'a> {
    /// Show every cell, also those the game does not draw.
    raw: bool,
    highlight: Option<&'a Mask>,
    dim: Option<&'a Mask>,
}

fn draw_cells(grid: &Grid, look: Look) -> Vec<String> {
    let marked = |mask: Option<&Mask>, x: usize, y: usize| mask.is_some_and(|mask| mask[y][x]);
    let mut lines = Vec::new();
    for (y, row) in grid.iter().enumerate() {
        let mut line = String::new();
        for (x, &cell) in row.iter().enumerate() {
            if !look.raw && !cell.is_visible() {
                line.push(' ');
                continue;
            }
            let glyph = match cell.glyph {
                0 | 32 if look.raw => '·',
                0..=254 => cp437(cell.glyph),
                _ => '?',
            };
            let dim = marked(look.dim, x, y);
            let shade = |color: [u8; 3]| {
                if dim {
                    color.map(|part| part / 4)
                } else {
                    color
                }
            };
            if marked(look.highlight, x, y) {
                line.push_str("\x1b[7;1m");
            }
            line.push_str(&fg(shade(cell.fg)));
            line.push_str(&bg(shade(cell.bg)));
            line.push(glyph);
            line.push_str(RESET);
        }
        lines.push(line);
    }
    lines
}

/// A box with a title; the active frame has a heavy border.
fn boxed(title: &str, lines: &[String], active: bool) -> Vec<String> {
    let columns = widest(lines).max(width(title) + 2);
    let (style, corners, across, side) = if active {
        ("\x1b[1;96m", ["┏", "┓", "┗", "┛"], "━", "┃")
    } else {
        ("\x1b[2m", ["┌", "┐", "└", "┘"], "─", "│")
    };
    let [top_left, top_right, bottom_left, bottom_right] = corners;
    let fill = across.repeat(columns - width(title) - 2);
    let mut out = vec![format!(
        "{style}{top_left} {title} {fill}{top_right}{RESET}"
    )];
    for line in lines {
        let line = pad(line, columns);
        out.push(format!("{style}{side}{RESET}{line}{style}{side}{RESET}"));
    }
    out.push(format!(
        "{style}{bottom_left}{}{bottom_right}{RESET}",
        across.repeat(columns)
    ));
    out
}

/// The visible layers laid on each other, in order.
struct Stack {
    grid: Grid,
    highlight: Mask,
    layers: usize,
}

/// The roles in the current frame.
#[derive(Default)]
struct FrameRoles {
    visible: usize,
    unresolved: Vec<[usize; 4]>,
    rows: Vec<String>,
    legend: Vec<(char, String)>,
}

impl Viewer {
    pub fn new(
        contract: Contract,
        root: &Path,
        sheets_folder: &Path,
        options: Options,
    ) -> Result<Self> {
        let mut entries: Vec<Entry> = Vec::new();
        if let Some(group) = &options.group {
            let layers = group
                .keys
                .iter()
                .map(|key| match contract.layer(key) {
                    Some(layer) => Ok(layer.clone()),
                    None => fail!("missing full-cell ledger record: {key}"),
                })
                .collect::<Result<Vec<_>>>()?;
            let Some(first) = layers.first() else {
                fail!("empty microscope packet");
            };
            entries.push(Entry {
                name: first.key_stem().to_owned(),
                origin: Origin::Group,
                layers,
            });
        } else {
            for layer in &contract.layers {
                if entries.last().is_none_or(|entry| entry.name != layer.sheet) {
                    let name = layer.sheet.clone();
                    entries.push(Entry {
                        name,
                        origin: Origin::Reviewed,
                        layers: Vec::new(),
                    });
                }
                if let Some(entry) = entries.last_mut() {
                    entry.layers.push(layer.clone());
                }
            }
            for (index, sheet) in contract.custom.sheets.iter().enumerate() {
                let entry = &sheet.contract;
                entries.push(Entry {
                    name: entry.source_xp_id.clone(),
                    origin: Origin::Custom(index),
                    layers: plain_layers(
                        &entry.source_xp_id,
                        &entry.source_xp,
                        &entry.source_sha256,
                        sheet.layers,
                        sheet.frame_size,
                    ),
                });
            }
        }

        let mut entry = 0;
        if options.group.is_none() {
            let name = match contract.layer(&options.source_key) {
                Some(layer) => layer.sheet.clone(),
                None if !options.source_key.is_empty() => key_stem(&options.source_key).to_owned(),
                None => contract.resolve_sheet(&options.sheet),
            };
            entry = match entries.iter().position(|entry| entry.name == name) {
                Some(found) => found,
                None if name.is_empty() => 0,
                None => {
                    entries.push(unknown_sheet(&name, sheets_folder)?);
                    entries.len() - 1
                }
            };
        }
        let Some(open) = entries.get(entry) else {
            fail!("the contract names no sheets");
        };
        let mut layer = 0;
        if !options.source_key.is_empty() {
            let Some(found) = open
                .layers
                .iter()
                .position(|layer| layer.key == options.source_key)
            else {
                fail!(
                    "source key not present in viewer scope: {}",
                    options.source_key
                );
            };
            layer = found;
        }
        Ok(Self {
            contract,
            root: root.to_path_buf(),
            sheets_folder: sheets_folder.to_path_buf(),
            entries,
            microscope: options.group,
            preview: options.preview,
            sheets: HashMap::new(),
            entry,
            layer,
            angle: 0,
            frame: 0,
            projection: 0,
            autoplay: true,
            autoplay_axis: Autoplay::Frames,
            role_focus: None,
            stack: options.stack,
            grid: true,
            compact: options.compact,
            highlight: !options.unhighlighted,
            hidden: BTreeSet::new(),
        })
    }

    fn layers(&self) -> &[Layer] {
        &self.entries[self.entry].layers
    }

    fn current(&self) -> &Layer {
        &self.layers()[self.layer]
    }

    /// The sheet of a layer, checked against the hash in the contract when it is opened.
    fn sheet(&mut self, layer: &Layer) -> Result<Rc<Sheet>> {
        let source = Path::new(&layer.source_path);
        let near = source.file_name().map(|name| self.sheets_folder.join(name));
        let path = near
            .filter(|path| path.is_file())
            .unwrap_or_else(|| self.root.join(source));
        if let Some(sheet) = self.sheets.get(&path) {
            return Ok(sheet.clone());
        }
        if !layer.source_sha256.is_empty() && file_sha256(&path)? != layer.source_sha256 {
            fail!(
                "source XP hash mismatch for {}: {}",
                layer.key,
                path.display()
            );
        }
        let sheet = Rc::new(Sheet::read(&path)?);
        if layer.index >= sheet.layers.len() {
            fail!("{}: the sheet has no such layer", layer.key);
        }
        self.sheets.insert(path, sheet.clone());
        Ok(sheet)
    }

    fn layout(&mut self) -> Result<Layout> {
        let layer = self.current().clone();
        let sheet = self.sheet(&layer)?;
        Ok(Layout::new(
            &sheet,
            &sheet.layers[layer.index],
            layer.frame_size,
        ))
    }

    /// Roles of the layer: reviewed ones, or those the contract of a custom sheet names.
    fn roles(&self, layer: &Layer) -> Vec<String> {
        match self.entries[self.entry].origin {
            Origin::Custom(index) => {
                let contract = &self.contract.custom.sheets[index].contract;
                if contract.visual_layer_index == layer.index {
                    contract.semantic_contributions.clone()
                } else {
                    Vec::new()
                }
            }
            _ => self.contract.reviewed_roles(layer),
        }
    }

    /// Reacts to a key; `false` ends the program.
    pub fn handle(&mut self, key: Key) -> Result<bool> {
        let Key::Char(key) = key else {
            return Ok(key != Key::Interrupt);
        };
        let count = self.layers().len();
        match key {
            'q' => return Ok(false),
            '}' => self.change_sheet(1),
            '{' => self.change_sheet(self.entries.len() - 1),
            ']' => self.change_layer((self.layer + 1) % count),
            '[' => self.change_layer((self.layer + count - 1) % count),
            '.' => self.angle = (self.angle + 1) % self.layout()?.rows,
            ',' => {
                let rows = self.layout()?.rows;
                self.angle = (self.angle + rows - 1) % rows;
            }
            'n' | 'p' | 'r' => {
                let layout = self.layout()?;
                match key {
                    _ if !layout.is_valid() => {}
                    'n' => self.frame = (self.frame + 1).min(layout.frames - 1),
                    'p' => self.frame = self.frame.saturating_sub(1),
                    _ => self.projection = (self.projection + 1) % layout.projections,
                }
            }
            ' ' => self.autoplay = !self.autoplay,
            'x' => {
                self.autoplay_axis = match self.autoplay_axis {
                    Autoplay::Frames => Autoplay::Angles,
                    Autoplay::Angles => Autoplay::Frames,
                }
            }
            'f' => {
                self.role_focus = match self.role_focus {
                    None => self.roles(self.current()).into_iter().next(),
                    Some(_) => None,
                }
            }
            'g' => self.grid = !self.grid,
            'c' => {
                self.grid = false;
                self.stack = !self.stack;
            }
            'h' => self.highlight = !self.highlight,
            'v' => {
                let key = self.current().key.clone();
                if !self.hidden.remove(&key) {
                    self.hidden.insert(key);
                }
            }
            'a' => self.hidden.clear(),
            _ => {}
        }
        Ok(true)
    }

    fn change_sheet(&mut self, step: usize) {
        if self.microscope.is_none() {
            self.entry = (self.entry + step) % self.entries.len();
            self.role_focus = None;
            self.change_layer(0);
        }
    }

    fn change_layer(&mut self, layer: usize) {
        self.layer = layer;
        self.angle = 0;
        self.frame = 0;
        self.projection = 0;
    }

    fn advance(&mut self) -> Result<()> {
        let layout = self.layout()?;
        if layout.is_valid() {
            match self.autoplay_axis {
                Autoplay::Frames => self.frame = (self.frame + 1) % layout.frames,
                Autoplay::Angles => self.angle = (self.angle + 1) % layout.rows,
            }
        }
        Ok(())
    }

    /// Shows screens and reads keys until the user quits.
    pub fn run(&mut self, terminal: &mut dyn Terminal) -> Result<()> {
        let failed = |error: io::Error| Error(format!("terminal: {error}"));
        loop {
            let screen = self.screen(terminal.size().0)?;
            terminal
                .write(&format!("{CLEAR}{screen}\n"))
                .map_err(failed)?;
            match terminal
                .key(self.autoplay.then_some(AUTOPLAY))
                .map_err(failed)?
            {
                Some(key) => {
                    if !self.handle(key)? {
                        return Ok(());
                    }
                }
                None if self.autoplay => self.advance()?,
                None => {}
            }
        }
    }

    /// The drawn layers that are not hidden, one over the other.
    fn stacked(&mut self, frame: usize) -> Result<Option<Stack>> {
        let mut layers: Vec<Layer> = self
            .layers()
            .iter()
            .filter(|layer| layer.index >= 2 && !self.hidden.contains(&layer.key))
            .cloned()
            .collect();
        layers.sort_by_key(|layer| layer.index);
        let Some(first) = layers.first() else {
            return Ok(None);
        };
        let sheet = self.sheet(first)?;
        let current = self.current().key.clone();
        let mut stack: Option<Stack> = None;
        for layer in &layers {
            let Some(cells) = sheet.layers.get(layer.index) else {
                continue;
            };
            let layout = Layout::new(&sheet, cells, layer.frame_size);
            if !layout.is_valid() {
                continue;
            }
            let column = layout.column(self.projection, frame);
            let cut = cut(cells, layer.frame_size, self.angle, column);
            let stack = stack.get_or_insert_with(|| Stack {
                grid: cut.iter().map(|row| vec![Cell::EMPTY; row.len()]).collect(),
                highlight: cut.iter().map(|row| vec![false; row.len()]).collect(),
                layers: layers.len(),
            });
            for (y, row) in cut.iter().enumerate().take(stack.grid.len()) {
                for (x, &cell) in row.iter().enumerate().take(stack.grid[y].len()) {
                    if cell.is_visible() {
                        stack.grid[y][x] = cell;
                        stack.highlight[y][x] = self.highlight && layer.key == current;
                    }
                }
            }
        }
        Ok(stack)
    }

    /// The text of the whole screen, for a window with this many columns.
    pub fn screen(&mut self, terminal_columns: usize) -> Result<String> {
        let mut out = self.header();
        out.push(String::new());
        out.extend(self.picture(terminal_columns)?);
        if self.compact {
            out.extend(self.compact_contract()?);
        } else {
            out.push(String::new());
            out.extend(match self.entries[self.entry].origin {
                Origin::Reviewed | Origin::Group => self.reviewed_contract()?,
                Origin::Custom(_) | Origin::Unknown => self.custom_contract()?,
            });
            out.push(String::new());
            out.push(
                "{ } XP  [ ] layer  , . angle  n/p frame  r projection  space autoplay  x axis"
                    .into(),
            );
            out.push(
                "g grid/detail  c isolated/stack  h highlight  v include/hide layer  \
                 a include all  f role-focus  q quit"
                    .into(),
            );
        }
        Ok(out.join("\n"))
    }

    fn header(&self) -> Vec<String> {
        let entry = &self.entries[self.entry];
        let layer = self.current();
        let name = if entry.origin == Origin::Group {
            layer.key_stem()
        } else {
            &entry.name
        };
        let inclusion = if self.hidden.contains(&layer.key) {
            "HIDDEN-FROM-STACK"
        } else {
            "INCLUDED"
        };
        let title = if self.compact {
            format!(
                "== SOURCE LAYER CONTRACT VIEWER · READ-ONLY == {name} · L{} · frame {} · \
                 angle {} · {inclusion}",
                layer.index,
                self.frame + 1,
                self.angle + 1
            )
        } else {
            let sheets = self.contract.totals.sheets;
            let position = match entry.origin {
                Origin::Reviewed => format!("  XP {}/{sheets}", self.entry + 1),
                Origin::Custom(index) => {
                    format!(
                        "  CUSTOM XP {}/{}",
                        index + 1,
                        self.contract.custom.sheets.len()
                    )
                }
                Origin::Unknown => "  XP WITHOUT CONTRACT".into(),
                Origin::Group => String::new(),
            };
            let view = match (self.grid, self.stack) {
                (true, _) => "GRID",
                (_, true) => "STACK",
                _ => "ISOLATED",
            };
            let autoplay = match self.autoplay_axis {
                _ if !self.autoplay => "OFF",
                Autoplay::Frames => "ON:frame",
                Autoplay::Angles => "ON:angle",
            };
            let focus = self.role_focus.as_ref();
            format!(
                "== SOURCE LAYER CONTRACT VIEWER (READ-ONLY) :: {name} =={position}  \
                 layer {}/{}  angle {}  projection {}  frame {}  view={view}  highlight={}  \
                 {inclusion}  autoplay={autoplay}{}",
                self.layer + 1,
                entry.layers.len(),
                self.angle,
                self.projection,
                self.frame,
                if self.highlight { "ON" } else { "OFF" },
                focus.map_or(String::new(), |role| format!("  ROLE-FOCUS={role}")),
            )
        };
        vec![title, self.corpus_line()]
    }

    fn corpus_line(&self) -> String {
        let totals = &self.contract.totals;
        match self.entries[self.entry].origin {
            Origin::Custom(_) => {
                let sheets = &self.contract.custom.sheets;
                format!(
                    "CUSTOM SHEETS: {} XP / {} raw layers, made for this project; not part of the \
                     reviewed corpus of {} XP",
                    sheets.len(),
                    sheets.iter().map(|sheet| sheet.layers).sum::<usize>(),
                    totals.sheets
                )
            }
            Origin::Unknown => {
                format!(
                    "NO CONTRACT names this sheet; the reviewed corpus has {} XP",
                    totals.sheets
                )
            }
            _ if self.compact => format!(
                "FROZEN CORPUS: {} XP · {} raw layers · {} visual · {} cells",
                totals.sheets,
                totals.layers,
                totals.visual_layers,
                thousands(totals.raw_cells)
            ),
            _ => format!(
                "CORPUS: {} XP / {} raw layers ({} hand-reviewed visual + {} engine metadata) / \
                 {} cells / {} visible",
                totals.sheets,
                totals.layers,
                totals.visual_layers,
                totals.metadata_layers,
                thousands(totals.raw_cells),
                thousands(totals.visible_cells)
            ),
        }
    }

    /// The selected frame of the selected layer; `None` when the sheet has no valid frames.
    fn selected_frame(&mut self) -> Result<Option<Grid>> {
        let layer = self.current().clone();
        let layout = self.layout()?;
        let sheet = self.sheet(&layer)?;
        let column = layout.column(self.projection, self.frame);
        Ok(layout.is_valid().then(|| {
            cut(
                &sheet.layers[layer.index],
                layer.frame_size,
                self.angle,
                column,
            )
        }))
    }

    fn picture(&mut self, terminal_columns: usize) -> Result<Vec<String>> {
        let layer = self.current().clone();
        let layout = self.layout()?;
        let selected = self.selected_frame()?;
        let raw = layer.index < 2;
        let caption = format!(
            "-- {}  (raw layer L{}, frame {}/{}, projection {}/{}, angle {}/{}, {}x{}) --",
            layer.key,
            layer.index,
            self.frame + 1,
            layout.frames,
            self.projection + 1,
            layout.projections,
            self.angle + 1,
            layout.rows,
            layer.frame_size.0,
            layer.frame_size.1
        );
        let mut out = Vec::new();
        if self.grid {
            if selected.is_some() {
                out.push(caption);
            }
            out.extend(self.panes(terminal_columns, &layer, &layout, selected)?);
        } else if self.stack {
            let Some(stack) = self.stacked(self.frame)? else {
                out.push("-- DISPLAY-ONLY VISUAL STACK: all visual layers hidden --".into());
                return Ok(out);
            };
            out.push(format!(
                "-- DISPLAY-ONLY VISUAL STACK ({} included; selected {} {}; ordinal overwrite; \
                 not compiler authority) --",
                stack.layers,
                layer.key,
                if self.highlight && !raw {
                    "highlighted"
                } else {
                    "unhighlighted"
                },
            ));
            let look = Look {
                highlight: Some(&stack.highlight),
                ..Look::default()
            };
            out.extend(draw_cells(&stack.grid, look));
        } else if let Some(grid) = selected {
            out.push(caption);
            let mask = grid
                .iter()
                .map(|row| vec![self.highlight; row.len()])
                .collect();
            out.extend(draw_cells(
                &grid,
                Look {
                    raw,
                    highlight: Some(&mask),
                    dim: None,
                },
            ));
        }
        Ok(out)
    }

    /// Three panes: the whole sprite, the selected layer, all frames of the angle.
    fn panes(
        &mut self,
        terminal_columns: usize,
        layer: &Layer,
        layout: &Layout,
        selected: Option<Grid>,
    ) -> Result<Vec<String>> {
        let raw = layer.index < 2;
        let sprite = match self.stacked(self.frame)? {
            Some(stack) => draw_cells(&stack.grid, Look::default()),
            None => vec!["all visual layers hidden".into()],
        };
        let sprite = boxed("FINAL SPRITE", &sprite, false);
        let look = Look {
            raw,
            ..Look::default()
        };
        let cells = draw_cells(&selected.unwrap_or_default(), look);
        let title = if self.compact {
            format!("SELECTED L{}", layer.index)
        } else {
            format!("SEMANTIC BIT · L{} · {}", layer.index, self.label(layer))
        };
        let part = boxed(&title, &cells, false);
        let used = widest(&sprite) + widest(&part) + 8;
        let room = terminal_columns.saturating_sub(used).max(24);
        let frames = self.frames(layer, layout, room)?;
        let title = if self.compact {
            format!(
                "ANIMATION · P{}/{} · selected bright",
                self.projection + 1,
                layout.projections
            )
        } else {
            format!(
                "ANIMATION GRID · PROJECTION {}/{} · selected bit bright · final sprite dim",
                self.projection + 1,
                layout.projections
            )
        };
        let frames = boxed(&title, &frames, false);
        if widest(&sprite) + widest(&part) + widest(&frames) + 4 <= terminal_columns {
            return Ok(columns(&[&sprite, &part, &frames], 2));
        }
        let mut out = columns(&[&sprite, &part], 2);
        out.push(String::new());
        out.extend(frames);
        Ok(out)
    }

    /// The name of the layer: its roles, else the hand label, else its key.
    fn label(&self, layer: &Layer) -> String {
        let roles = self.roles(layer);
        if !roles.is_empty() {
            return roles.join(";");
        }
        if !layer.proposed_roles.is_empty() {
            return layer.proposed_roles.join(";");
        }
        let hand = layer.hand_label.as_deref().unwrap_or("").trim();
        if hand.is_empty() {
            layer.key.clone()
        } else {
            hand.to_owned()
        }
    }

    /// Every frame of the angle: the layer in full colour over the darkened sprite.
    fn frames(&mut self, layer: &Layer, layout: &Layout, room: usize) -> Result<Vec<String>> {
        if !layout.is_valid() {
            let lengths: Vec<String> = layout.animations.iter().map(usize::to_string).collect();
            return Ok(vec![format!(
                "{}: atlas topology mismatch; columns={} projs={} anims=[{}]",
                layer.key,
                layout.columns,
                layout.projections,
                lengths.join(", ")
            )]);
        }
        let sheet = self.sheet(layer)?;
        let total = layout.frames;
        let current = self.frame.min(total - 1);
        let shown = if self.compact && total > 3 {
            let start = current.saturating_sub(1).min(total - 3);
            start..start + 3
        } else {
            0..total
        };
        let raw = layer.index < 2;
        let mut tiles = Vec::new();
        for frame in shown {
            let Some(stack) = self.stacked(frame)? else {
                continue;
            };
            let column = layout.column(self.projection, frame);
            let selected = cut(
                &sheet.layers[layer.index],
                layer.frame_size,
                self.angle,
                column,
            );
            let (merged, dim) = over(&stack.grid, &selected, raw);
            let lines = draw_cells(
                &merged,
                Look {
                    raw,
                    dim: Some(&dim),
                    highlight: None,
                },
            );
            tiles.push(boxed(
                &format!("FRAME {}/{total}", frame + 1),
                &lines,
                frame == current,
            ));
        }
        let Some(first) = tiles.first() else {
            return Ok(vec![format!("{}: no renderable frames", layer.key)]);
        };
        let per_row = (room / (widest(first) + 1)).clamp(1, 6);
        let mut out = Vec::new();
        for row in tiles.chunks(per_row) {
            if !out.is_empty() {
                out.push(String::new());
            }
            let row: Vec<&[String]> = row.iter().map(Vec::as_slice).collect();
            out.extend(columns(&row, 1));
        }
        Ok(out)
    }

    /// The roles of the cells in the current frame.
    fn frame_roles(&mut self) -> Result<FrameRoles> {
        let layer = self.current().clone();
        let layout = self.layout()?;
        let column = layout.column(self.projection, self.frame);
        let unit = self.contract.unit(&layer);
        let Some(grid) = self.preview_of(&layer).or(unit.map(|unit| &unit.grid)) else {
            return self.custom_frame_roles(&layer);
        };
        let mut known: BTreeSet<&[String]> = BTreeSet::new();
        for y in 0..grid.height {
            for x in 0..grid.width {
                if let Some(kind) = grid.kind([self.angle, column, y, x])
                    && !kind.roles.is_empty()
                {
                    known.insert(&kind.roles);
                }
            }
        }
        let tokens: Vec<&[String]> = known.into_iter().collect();
        let token = |index: usize| TOKENS.get(index).map_or('*', |&token| char::from(token));
        let mut out = FrameRoles::default();
        for y in 0..grid.height {
            let mut row = String::new();
            for x in 0..grid.width {
                let place = [self.angle, column, y, x];
                row.push(match grid.kind(place) {
                    Some(kind) if kind.visible => {
                        out.visible += 1;
                        match tokens.iter().position(|roles| *roles == kind.roles) {
                            Some(index) => token(index),
                            None => {
                                out.unresolved.push(place);
                                '?'
                            }
                        }
                    }
                    _ => '.',
                });
            }
            out.rows.push(row);
        }
        out.legend = tokens
            .iter()
            .enumerate()
            .map(|(i, roles)| (token(i), roles.join(";")))
            .collect();
        Ok(out)
    }

    fn preview_of(&self, layer: &Layer) -> Option<&RoleGrid> {
        self.preview
            .as_ref()
            .filter(|(key, _)| *key == layer.key)
            .map(|(_, grid)| grid)
    }

    /// Without a review the visible cells have the one role the contract gives the layer.
    fn custom_frame_roles(&mut self, layer: &Layer) -> Result<FrameRoles> {
        let mut out = FrameRoles::default();
        let roles = self.roles(layer);
        let mark = if roles.is_empty() { '?' } else { 'A' };
        for (y, row) in self
            .selected_frame()?
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let mut line = String::new();
            for (x, cell) in row.iter().enumerate() {
                let visible = layer.index < 2 || cell.is_visible();
                if visible {
                    out.visible += 1;
                    if roles.is_empty() {
                        out.unresolved.push([self.angle, self.frame, y, x]);
                    }
                }
                line.push(if visible { mark } else { '.' });
            }
            out.rows.push(line);
        }
        if !roles.is_empty() {
            out.legend.push(('A', roles.join(";")));
        }
        Ok(out)
    }

    fn compact_contract(&mut self) -> Result<Vec<String>> {
        let layer = self.current().clone();
        let roles = |layer: &Layer| or(&self.roles(layer).join(";"), "<unresolved>");
        let composition: Vec<String> = self
            .layers()
            .iter()
            .filter(|layer| layer.index >= 2)
            .map(|layer| {
                let state = if self.hidden.contains(&layer.key) {
                    "hidden"
                } else {
                    "shown"
                };
                format!("L{} {} [{state}]", layer.index, roles(layer))
            })
            .collect();
        let selected = roles(&layer);
        let (title, authority) = match self.entries[self.entry].origin {
            Origin::Reviewed | Origin::Group => (
                "FROZEN SOURCE-LAYER CONTRACT",
                self.contract.authority.clone(),
            ),
            Origin::Custom(_) => (
                "CUSTOM SOURCE CONTRACT (cells not reviewed)",
                self.contract.custom.owner.clone(),
            ),
            Origin::Unknown => ("NO CONTRACT", "none".to_owned()),
        };
        let frame = self.frame_roles()?;
        Ok(vec![
            String::new(),
            format!("-- {title} --"),
            format!("COMPOSITION: {}", composition.join(" + ")),
            format!(
                "SELECTED: L{} {selected} · {}/{} visible cells assigned · {} unresolved",
                layer.index,
                frame.visible - frame.unresolved.len(),
                frame.visible,
                frame.unresolved.len()
            ),
            format!("AUTHORITY: {authority} · runtime_authoritative:false · READ-ONLY"),
            String::new(),
            "[ / ] layer   n / p frame   . / , angle   v show/hide   q quit".into(),
        ])
    }

    /// What the game does with the layer, in the original engine and in Y9-2.
    fn engine_lines(&mut self) -> Result<[String; 2]> {
        let index = self.current().index;
        let layer = self.current().clone();
        let sheet = self.sheet(&layer)?;
        let last = index == sheet.layers.len() - 1;
        let swoosh = last && is_swoosh(&sheet.layers[index]);
        let (upstream, local) = match index {
            0 => (
                "L0 color key (bg) -- upstream sprite.cpp:350".to_owned(),
                "L0 color key (bg) -- local engine/sprite.cpp:619".to_owned(),
            ),
            1 => (
                "L1 height channel glyph -- upstream sprite.cpp:351".to_owned(),
                "L1 height channel glyph -- local engine/sprite.cpp:620".to_owned(),
            ),
            2 => (
                "L2 primary visual / base accumulator -- upstream sprite.cpp:352".to_owned(),
                "L2 primary visual / base accumulator -- local engine/sprite.cpp:621".to_owned(),
            ),
            _ if swoosh => (
                "final layer fg==cyan -> swoosh composition -- upstream sprite.cpp:361".to_owned(),
                "final layer fg==cyan -> swoosh composition -- local engine/sprite.cpp:1034-1200"
                    .to_owned(),
            ),
            _ if last => (
                "final overlay -> folds into L2 -- upstream sprite.cpp:354-360".to_owned(),
                "final overlay overwrites L2 -- local engine/sprite.cpp:1029-1044, 1201-1203"
                    .to_owned(),
            ),
            _ => (
                format!(
                    "overlay L{index} -> folds into L2 in ordinal order -- upstream \
                     sprite.cpp:354-360"
                ),
                format!(
                    "overlay L{index} overwrites L2 -- local engine/sprite.cpp:1029-1044, 1201-1203"
                ),
            ),
        };
        Ok([
            format!("engine (upstream 8ff75d0c): {upstream}"),
            format!("engine (local Y9-2): {local}"),
        ])
    }

    fn reviewed_contract(&mut self) -> Result<Vec<String>> {
        let layer = self.current().clone();
        let text = |value: &Option<String>| value.clone().unwrap_or_else(|| "None".into());
        let quote = |value: &Option<String>| value.as_deref().map_or("None".into(), quoted);
        let mut out = vec![
            "-- IMMUTABLE HAND + PROPOSAL EVIDENCE (authority:false) --".to_owned(),
            format!(
                "hand[{}]: {}",
                text(&layer.hand_status),
                quote(&layer.hand_label)
            ),
        ];
        let note = layer.hand_note.as_deref().unwrap_or("");
        if !note.is_empty() && layer.hand_note != layer.hand_label {
            out.push(format!("hand_note: {}", quoted(note)));
        }
        out.push(format!(
            "machine_guess: {} ({})",
            quote(&layer.machine_guess),
            text(&layer.machine_guess_source)
        ));
        out.push(format!(
            "PROPOSAL ROLE: {}   topology_class: {}   queue: {}",
            or(&layer.proposed_roles.join(";"), "<none>"),
            text(&layer.topology_class),
            text(&layer.queue_class)
        ));
        if let Some(microscope) = &self.microscope {
            out.extend(microscope_lines(microscope, &layer.key));
        }
        out.push(format!(
            "blockers: {}",
            or(&layer.blockers.join(", "), "none")
        ));
        out.extend(self.engine_lines()?);
        out.push(format!("neighbors: {}", self.neighbours(&layer)));
        out.push(peers("glyph exact-match peers", &layer.exact_matches, 6));
        out.push(peers("glyph near-match peers", &layer.near_matches, 6));
        if let Some(contradiction) = layer.contradictions.first() {
            out.push(format!("contradiction: {contradiction}"));
        }
        if !layer.topology_note.is_empty() {
            out.push(format!("topology_note: {}", layer.topology_note));
        }

        let preview = self.preview_of(&layer).is_some();
        let (title, authority) = if preview {
            ("ASSIGNMENT PREVIEW", "false")
        } else {
            (
                "FROZEN REVIEWED FULL-CELL SOURCE CONTRACT",
                self.contract.authority.as_str(),
            )
        };
        out.push(String::new());
        out.push(format!(
            "-- {title} (authority:{authority}, runtime_authoritative:false, read-only) --"
        ));
        out.push(format!("source_xp: {}", layer.source_path));
        if let Some(unit) = self.contract.unit(&layer) {
            let decision = match unit.decided {
                _ if preview => "preview",
                true => "recorded",
                false => "pending",
            };
            out.push(format!(
                "review_unit: {}  state={}  decision={decision}",
                unit.id, unit.state
            ));
        }
        let frame = self.frame_roles()?;
        out.extend(assignment_lines(&frame));
        let roles = self.roles(&layer).join(";");
        out.push(format!("reviewed_roles: {}", or(&roles, "<none>")));
        if !frame.unresolved.is_empty() {
            out.push(unresolved_line(&frame));
        }

        out.push(String::new());
        out.push(if self.microscope.is_some() {
            "-- ROLE GRID (group members; current stem highlighted) --".into()
        } else {
            "-- ROLE GRID (this stem's visual layers) --".into()
        });
        for member in self.layers() {
            out.push(format!(
                "{} L{}  reviewed={:28} proposal={} class={}",
                self.member_mark(member),
                member.index,
                or(&self.roles(member).join(";"), "<none>"),
                or(&member.proposed_roles.join(";"), "<none>"),
                text(&member.topology_class)
            ));
        }
        if let Some(focus) = &self.role_focus {
            out.push(String::new());
            out.push(format!("-- ROLE-FOCUS EVIDENCE :: {focus} --"));
            let hits: Vec<String> = self
                .focus_hits(focus)
                .iter()
                .map(|key| quoted(key))
                .collect();
            let hits = if hits.is_empty() {
                "none".into()
            } else {
                format!("[{}]", hits.join(", "))
            };
            out.push(format!(
                "layers in this stem with reviewed role {focus}: {hits}"
            ));
            out.push(peers(
                "current layer byte-identical peers",
                &layer.exact_matches,
                8,
            ));
        }
        Ok(out)
    }

    fn focus_hits(&self, focus: &String) -> Vec<&str> {
        let layers = self
            .layers()
            .iter()
            .filter(|layer| self.roles(layer).contains(focus));
        layers.map(|layer| layer.key.as_str()).collect()
    }

    /// Marks of a layer in the list: selected, has the focused role, shown, highlighted.
    fn member_mark(&self, layer: &Layer) -> String {
        let selected = layer.key == self.current().key;
        let focused = self
            .role_focus
            .as_ref()
            .is_some_and(|focus| self.roles(layer).contains(focus));
        format!(
            "{}{}{}{} {:18}",
            if selected { '>' } else { ' ' },
            if focused { '*' } else { ' ' },
            if self.hidden.contains(&layer.key) {
                '-'
            } else {
                '+'
            },
            if selected && self.highlight { 'H' } else { ' ' },
            layer.key
        )
    }

    /// The layers directly below and above in the same sheet, with their roles.
    fn neighbours(&self, layer: &Layer) -> String {
        let index = layer.index as i64;
        let mut out = Vec::new();
        for other in [index - 1, index + 1] {
            if other < 2 {
                out.push(format!("L{other}=<metadata>"));
                continue;
            }
            let same_sheet = |member: &&Layer| {
                member.index as i64 == other
                    && (self.microscope.is_none() || member.key_stem() == layer.key_stem())
            };
            if let Some(member) = self.layers().iter().rev().find(same_sheet) {
                out.push(format!(
                    "L{other}={}[{}]",
                    or(&self.roles(member).join(";"), "<none>"),
                    member.topology_class.as_deref().unwrap_or("None")
                ));
            }
        }
        or(&out.join(", "), "none")
    }

    /// The contract of a sheet outside the reviewed corpus.
    fn custom_contract(&mut self) -> Result<Vec<String>> {
        let layer = self.current().clone();
        let mut out = Vec::new();
        if let Origin::Custom(index) = self.entries[self.entry].origin {
            let Custom {
                authority,
                owner,
                sheets,
            } = &self.contract.custom;
            let entry = &sheets[index].contract;
            out.push(format!(
                "-- CUSTOM SOURCE CONTRACT (authority:{authority}, {owner}) --"
            ));
            out.push(
                "This sheet has no hand notes and no cell review; its contract gives one role to \
                 a whole layer."
                    .into(),
            );
            out.push(format!("source_xp: {}", entry.source_xp));
            out.push(format!("source_sha256: {}", entry.source_sha256));
            out.push(format!("source_commit: {}", entry.source_commit));
            out.push(format!("source_kind: {}", entry.source_kind));
            out.push(format!("review_unit: {}", entry.review_unit_id));
            out.push(format!("visual_layer: L{}", entry.visual_layer_index));
            out.push(format!(
                "render_operations: {}",
                entry.render_operations.join(";")
            ));
            out.push(format!(
                "semantic_contributions: {}",
                entry.semantic_contributions.join(";")
            ));
        } else {
            out.push("-- NO CONTRACT --".into());
            out.push(format!("source_xp: {}", layer.source_path));
        }
        out.extend(self.engine_lines()?);
        out.push(String::new());
        out.push(format!(
            "-- CELLS OF L{} (not reviewed one by one) --",
            layer.index
        ));
        let frame = self.frame_roles()?;
        out.extend(assignment_lines(&frame));
        out.push(String::new());
        out.push("-- LAYERS OF THIS SHEET --".into());
        for member in self.layers() {
            out.push(format!(
                "{} L{}  contract={}",
                self.member_mark(member),
                member.index,
                or(&self.roles(member).join(";"), "<none>")
            ));
        }
        Ok(out)
    }
}

/// The layers of a sheet about which only the file is known.
fn plain_layers(
    name: &str,
    source_path: &str,
    sha256: &str,
    count: usize,
    frame_size: (usize, usize),
) -> Vec<Layer> {
    (0..count)
        .map(|index| Layer {
            key: format!("{name}-L{index}"),
            sheet: name.to_owned(),
            source_path: source_path.to_owned(),
            source_sha256: sha256.to_owned(),
            index,
            frame_size,
            ..Layer::default()
        })
        .collect()
}

/// A sheet no contract names: a path, or a name in the folder of the sheets.
fn unknown_sheet(name: &str, folder: &Path) -> Result<Entry> {
    let paths = [
        PathBuf::from(name),
        folder.join(name),
        folder.join(format!("{name}.xp")),
    ];
    let Some(path) = paths.into_iter().find(|path| path.is_file()) else {
        fail!("no frozen contract layers for stem {name}");
    };
    let sheet = Sheet::read(&path)?;
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let path = crate::resolve(&path);
    let layers = plain_layers(
        &stem,
        &path.to_string_lossy(),
        "",
        sheet.layers.len(),
        frame_size(&sheet),
    );
    if layers.is_empty() {
        fail!("{} has no layers", path.display());
    }
    Ok(Entry {
        name: stem,
        origin: Origin::Unknown,
        layers,
    })
}

/// The selected cells over the sprite, and which cells belong to the sprite.
fn over(sprite: &Grid, selected: &Grid, raw: bool) -> (Grid, Mask) {
    let height = sprite.len().max(selected.len());
    let width = sprite
        .iter()
        .chain(selected)
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let at = |grid: &Grid, x: usize, y: usize| {
        grid.get(y)
            .and_then(|row| row.get(x))
            .copied()
            .unwrap_or(Cell::EMPTY)
    };
    let mut merged = vec![Vec::with_capacity(width); height];
    let mut dim = vec![Vec::with_capacity(width); height];
    for y in 0..height {
        for x in 0..width {
            let cell = at(selected, x, y);
            let shown = raw || cell.is_visible();
            merged[y].push(if shown { cell } else { at(sprite, x, y) });
            dim[y].push(!shown);
        }
    }
    (merged, dim)
}

/// Whether most cells of the layer are cyan: the engine draws them as a sword swing.
fn is_swoosh(layer: &SheetLayer) -> bool {
    let used = || {
        layer
            .cells()
            .iter()
            .filter(|cell| !matches!(cell.glyph, 0 | 32))
    };
    let cyan = used().filter(|cell| cell.fg == [0, 255, 255]).count();
    cyan > 0 && cyan * 2 >= used().count()
}

fn or(text: &str, empty: &str) -> String {
    if text.is_empty() { empty } else { text }.to_owned()
}

fn peers(title: &str, keys: &[String], limit: usize) -> String {
    let shown = &keys[..keys.len().min(limit)];
    let more = if keys.len() > limit { " ..." } else { "" };
    format!("{title} ({}): {}{more}", keys.len(), shown.join(", "))
}

fn assignment_lines(frame: &FrameRoles) -> Vec<String> {
    let mut out = vec![
        format!(
            "current_frame: visible={} assigned={} unresolved={}",
            frame.visible,
            frame.visible - frame.unresolved.len(),
            frame.unresolved.len()
        ),
        "assignment_grid: .=transparent ?=unresolved".to_owned(),
    ];
    out.extend(frame.rows.iter().map(|row| format!("  {row}")));
    out.extend(
        frame
            .legend
            .iter()
            .map(|(token, roles)| format!("  {token}={roles}")),
    );
    out
}

fn unresolved_line(frame: &FrameRoles) -> String {
    let shown: Vec<String> = frame
        .unresolved
        .iter()
        .take(12)
        .map(|[angle, frame, y, x]| format!("({angle}, {frame}, {y}, {x})"))
        .collect();
    let more = if frame.unresolved.len() > 12 {
        " ..."
    } else {
        ""
    };
    format!("unresolved_coordinates: [{}]{more}", shown.join(", "))
}

fn microscope_lines(microscope: &Microscope, key: &str) -> Vec<String> {
    let mut out = vec![
        String::new(),
        "-- MICROSCOPE PACKET (authority:false) --".to_owned(),
    ];
    let null = Value::Null;
    if let Some(card) = microscope.cards.get(key) {
        let field = |name: &str| python(card.get(name).unwrap_or(&null));
        out.push(format!("group: {}", microscope.name));
        out.push(format!(
            "dump_scope: frame 0 / angle 0 only; all_atlas_visible_count: {} (full atlas)",
            field("all_atlas_visible_count")
        ));
        let dump = card.get("frame_dump").unwrap_or(&null);
        let part = |name: &str| python(&dump[name]);
        out.push(format!(
            "frame_dump: angle {}/{}, frame {}/{}, size {}x{}, visible_cells {}",
            part("angle"),
            part("angle_count"),
            part("frame"),
            part("frame_count"),
            part("fw"),
            part("fh"),
            dump["visible_cells"].as_array().map_or(0, Vec::len)
        ));
        out.push(format!("visible_glyph_set: {}", field("visible_glyph_set")));
        if let Some(Value::Object(kinds)) = card.get("cell_type_histogram")
            && !kinds.is_empty()
        {
            let used = kinds.iter().filter(|(kind, count)| {
                *kind != "transparent" && count.as_i64().is_some_and(|count| count > 0)
            });
            let used: Map<String, Value> = used
                .map(|(kind, count)| (kind.clone(), count.clone()))
                .collect();
            out.push(format!(
                "cell_type_histogram: {}",
                python(&Value::Object(used))
            ));
        }
        let cells = card.get("coordinate_index").and_then(Value::as_object);
        let cells = cells.into_iter().flat_map(Map::values);
        let occupied = cells
            .clone()
            .filter(|cell| cell["cell_type"] != "transparent")
            .count();
        out.push(format!(
            "coordinate_index_size: {}  occupied_coords: {occupied}",
            cells.count()
        ));
    }
    let refs = &microscope.engine_refs;
    for (title, engine, refs) in [
        (
            "upstream_engine_ref (pinned @ 8ff75d0c):",
            "",
            &refs.upstream_engine_ref,
        ),
        (
            "local_engine_correspondence (mutable Y9-2 implementation):",
            "engine/",
            &refs.local_engine_correspondence,
        ),
    ] {
        if !refs.is_empty() {
            out.push(title.to_owned());
        }
        for (name, entry) in refs {
            let ranges: Vec<&str> = entry["ranges"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let summary = entry["summary"].as_str().unwrap_or_default();
            out.push(format!(
                "  {name}: {engine}sprite.cpp {} — {summary}",
                ranges.join(", ")
            ));
        }
    }
    out
}
