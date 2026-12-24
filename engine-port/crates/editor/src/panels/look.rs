//! Undo, and how the map looks: glyphs, materials and palettes.

use asciicker_sim::a3d::MatCell;

use crate::glyphs::{self, Category, PRESETS};
use crate::materials::{ELEVATIONS, Material, PaletteColors, Parts, Rgb, SHADES, THEMES};
use crate::widgets::{DIM, NOTICE, Response, TEXT, Ui};
use crate::window::Rect;
use crate::workbench::{Display, Workbench};

/// Colors of glyphs that have none of their own.
const INK: Rgb = [235, 235, 235];
const PAPER: Rgb = [18, 18, 18];
/// Extended glyphs that are shown at once, and how many in a row.
const PAGE: usize = 48;
const PAGE_ROW: usize = 16;
const ELEVATION_NAMES: [&str; ELEVATIONS] = ["FLAT  ", "GENTLE", "SLOPE ", "STEEP "];

/// Glyphs from dark to bright for all shades of a material.
const RAMPS: [(&str, &[u8]); 8] = [
    ("Legible: stable readability", b".:-=+*#%@"),
    ("Dense: more texture", b".,:;irsX"),
    ("Silhouette: preserves edges", b".:-=+*#%@/\\|_"),
    ("Organic: natural/vegetation feel", b".,;:~*#"),
    ("Minimal: sparse and quiet", b".\xfa:"),
    ("Blocks: solid shading", b"\xfa\xb0\xb1\xb2\xdb"),
    ("Halves: half blocks", b"\xdc\xdd\xde\xdf\xdb"),
    ("Geometric: dots and squares", b"\xfa\x07\x09\xfe\xdb"),
];

/// A row that a slider changes, with the material as it was before.
#[derive(Debug, Clone, Copy)]
struct PeakEdit {
    before: Material,
    index: usize,
}

#[derive(Debug)]
pub struct LookPanel {
    /// Of code page 437, or the id of an extended one.
    pub glyph: u32,
    glyph_filter: String,
    category: Option<Category>,
    page: usize,
    custom: [u8; SHADES],
    /// Column of the custom ramp that is edited.
    custom_slot: Option<usize>,
    parts: Parts,
    foreground: Rgb,
    background: Rgb,
    raw_cells: bool,
    copied_row: Option<([MatCell; SHADES], [u32; SHADES])>,
    /// Where a drag over the raw cells began.
    ramp_from: Option<[usize; 2]>,
    peak_edit: Option<PeakEdit>,
    color: usize,
    all_colors: bool,
    /// The palette before one of its colors was dragged.
    color_edit: Option<(usize, PaletteColors)>,
}

impl Default for LookPanel {
    fn default() -> Self {
        Self {
            glyph: b'#'.into(),
            glyph_filter: String::new(),
            category: None,
            page: 0,
            custom: spread(RAMPS[0].1),
            custom_slot: None,
            parts: Parts {
                glyph: true,
                foreground: true,
                background: true,
            },
            foreground: [51, 77, 102],
            background: [51, 51, 26],
            raw_cells: true,
            copied_row: None,
            ramp_from: None,
            peak_edit: None,
            color: 0,
            all_colors: false,
            color_edit: None,
        }
    }
}

fn spread(glyphs: &[u8]) -> [u8; SHADES] {
    std::array::from_fn(|shade| glyphs[shade * glyphs.len() / SHADES])
}

/// Where a widget is in pixels, if it is visible.
fn pixels(ui: &Ui, response: &Response) -> Option<Rect> {
    let place = response.rect.common(&ui.canvas.clip);
    let [w, h] = ui.input.cell;
    (place.w > 0 && place.h > 0).then(|| {
        [
            place.x * w,
            place.y * h,
            (place.x + place.w) * w,
            (place.y + place.h) * h,
        ]
    })
}

impl Workbench {
    pub(crate) fn undo_section(&mut self, ui: &mut Ui) {
        if !ui.header("Undo / Redo", true) {
            return;
        }
        let history = &self.editor.document.history;
        let (undo, redo) = (history.can_undo(), history.can_redo());
        let steps = [
            ("<<", undo, false, 0),
            ("<", undo, false, 1),
            (">", redo, true, 1),
            (">>", redo, true, 0),
        ];
        for (name, possible, forwards, depth) in steps {
            if ui.disabled_if(!possible, |ui| ui.repeating(name)) {
                if forwards {
                    self.editor.redo(depth);
                } else {
                    self.editor.undo(depth);
                }
            }
            ui.same_line();
        }
        if ui.disabled_if(!undo && !redo, |ui| ui.button("PURGE")) {
            self.editor.document.history.clear();
        }
        ui.same_line();
        ui.label(&format!("{} BYTES", self.editor.document.history.bytes()));
    }

    pub(crate) fn character_section(&mut self, ui: &mut Ui) {
        if !ui.header("Character", true) {
            return;
        }
        let step = ui.arrows("fonts");
        let last = self.fonts.list.len().saturating_sub(1);
        self.fonts.active = self
            .fonts
            .active
            .saturating_add_signed(step as isize)
            .min(last);
        if let Some(font) = self.fonts.font() {
            ui.same_line();
            ui.label(&format!("{}  [{}]", font.name, self.fonts.active));
            ui.label(&format!(
                "CELL SIZE: {}x{} px",
                font.glyph[0], font.glyph[1]
            ));
        }
        self.code_page(ui);
        if ui.header("Extended Glyphs", true) {
            self.extended_glyphs(ui);
        }
        let shown = glyphs::fallback(self.look.glyph);
        match ui.arrows("glyphs") {
            0 => {}
            step => self.look.glyph = shown.saturating_add_signed(step as i8).into(),
        }
        ui.same_line();
        if self.look.glyph > 0xff {
            ui.dim(&format!("CP437 0x{shown:02X}"));
            ui.dim("The pixels of extended glyphs can not be edited.");
        } else {
            ui.label(&glyphs::describe(self.look.glyph));
            self.pixel_editor(ui, shown);
        }
        self.ramps(ui);
    }

    /// All glyphs of the code page to choose from.
    fn code_page(&mut self, ui: &mut Ui) {
        let active = usize::from(glyphs::fallback(self.look.glyph));
        for y in 0..16 {
            let clicked = ui.glyph_row(16, |ui, x| {
                let glyph = x + y * 16;
                let ink = if glyph == active {
                    [255; 3]
                } else if x == active % 16 || y == active / 16 {
                    [150; 3]
                } else {
                    [110; 3]
                };
                let paper = if glyph == active {
                    [40, 130, 220]
                } else {
                    PAPER
                };
                let response = ui.glyphs(glyph, &[(glyph as u32, ink, paper); 1], false);
                ui.tooltip(&response, || {
                    let mut text = glyphs::describe(glyph as u32);
                    if let Some(slot) = self.look.custom_slot {
                        text += &format!("\nCustom slot {slot} will update on click.");
                    }
                    text
                });
                response.clicked
            });
            if let Some(x) = clicked.iter().position(|clicked| *clicked) {
                let glyph = x + y * 16;
                self.look.glyph = glyph as u32;
                if let Some(slot) = &mut self.look.custom_slot {
                    self.look.custom[*slot] = glyph as u8;
                    *slot = (*slot + 1).min(SHADES - 1);
                }
            }
        }
    }

    fn extended_glyphs(&mut self, ui: &mut Ui) {
        let manifest = &self.editor.document.manifest;
        if manifest.is_empty() {
            ui.dim("Extended manifest unavailable: extended-glyph material edits disabled.");
            return;
        }
        self.glyph_panel.frames += 1;
        let look = &mut self.look;
        ui.text_field("filter", &mut look.glyph_filter, 16);
        ui.same_line();
        ui.label("Filter");
        let names: Vec<&str> = std::iter::once("All")
            .chain(Category::ALL.iter().map(|(_, name)| *name))
            .collect();
        let active = look.category.and_then(|category| {
            Category::ALL
                .iter()
                .position(|(other, _)| *other == category)
        });
        let active = active.map_or(0, |i| i + 1);
        if let Some(chosen) = ui.choices(&names, Some(active)) {
            let chosen = if chosen == active { 0 } else { chosen };
            look.category = chosen.checked_sub(1).map(|i| Category::ALL[i].0);
            look.page = 0;
        }
        let filter = look.glyph_filter.to_lowercase();
        let mut found = manifest.glyphs();
        let admitted = found.len();
        found.retain(|&glyph| {
            look.category
                .is_none_or(|category| category == Category::of(glyph))
                && format!("{glyph} {}", glyphs::describe(glyph))
                    .to_lowercase()
                    .contains(&filter)
        });
        let pages = found.len().div_ceil(PAGE).max(1);
        look.page = look.page.min(pages - 1);
        let page: Vec<u32> = found
            .iter()
            .copied()
            .skip(look.page * PAGE)
            .take(PAGE)
            .collect();
        for row in page.chunks(PAGE_ROW) {
            ui.glyph_row(row.len(), |ui, i| {
                let glyph = row[i];
                let paper = if glyph == look.glyph {
                    [40, 130, 220]
                } else {
                    PAPER
                };
                let response = ui.glyphs(glyph, &[(glyph, INK, paper); 1], false);
                ui.tooltip(&response, || glyphs::describe(glyph));
                if self.glyph_panel.first_glyph.is_none() {
                    let place = pixels(ui, &response);
                    self.glyph_panel.first_glyph = place.map(|place| (glyph, place));
                }
                if response.clicked {
                    look.glyph = glyph;
                }
            });
        }
        let step = ui.arrows("pages");
        look.page = look
            .page
            .saturating_add_signed(step as isize)
            .min(pages - 1);
        ui.same_line();
        ui.label(&format!("page {}/{pages}", look.page + 1));
        ui.dim(&format!("{} of {admitted} admitted glyphs.", found.len()));
        if look.glyph > 0xff {
            ui.glyphs("chosen", &[(look.glyph, INK, PAPER); 3], false);
            ui.same_line();
            ui.label(&format!("GlyphId {}", look.glyph));
            if let Some(label) = glyphs::find(look.glyph) {
                ui.label(&format!("Label: {}", label.name));
            }
            let shown = self.editor.document.shown_glyph(look.glyph);
            let fallback = shown.unwrap_or_else(|| glyphs::fallback(look.glyph));
            ui.label(&format!("Fallback CP437: 0x{fallback:02X}"));
        }
    }

    /// The glyph in the active font; clicks turn pixels on and off.
    fn pixel_editor(&mut self, ui: &mut Ui, glyph: u8) {
        let Some(font) = self.fonts.font() else {
            return;
        };
        let [w, h] = font.glyph;
        let mut clicked = None;
        for y in 0..h {
            ui.glyph_row(w, |ui, x| {
                let paper = if font.pixel(glyph, [x, y]) {
                    [170; 3]
                } else {
                    [40; 3]
                };
                if ui
                    .glyphs((x, y), &[(b' '.into(), paper, paper); 1], false)
                    .clicked
                {
                    clicked = Some([x, y]);
                }
            });
        }
        if let Some(at) = clicked {
            let active = self.fonts.active;
            self.fonts.list[active].toggle(glyph, at);
            self.fonts.revision += 1;
        }
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Material)) {
        let index = self.editor.material.into();
        self.editor.document.edit_material(index, edit);
    }

    /// Ramps of glyphs for the whole material.
    fn ramps(&mut self, ui: &mut Ui) {
        ui.label("Glyph Presets");
        let custom = self.look.custom;
        let names = RAMPS.iter().copied().chain([("Custom", &custom[..])]);
        for (i, (name, glyphs)) in names.enumerate() {
            let cells: Vec<_> = glyphs
                .iter()
                .map(|&glyph| (glyph.into(), INK, [44, 62, 92]))
                .collect();
            let response = ui.glyphs(("ramp", i), &cells, false);
            ui.tooltip(&response, || name.into());
            if response.clicked {
                let glyphs = spread(glyphs).map(u32::from);
                self.edit(|material| material.set_glyphs(&glyphs));
            }
            if i % 2 == 0 {
                ui.same_line();
            }
        }
        let is_open = self.look.custom_slot.is_some();
        if ui.button(if is_open { "[close]" } else { "[edit]" }) {
            self.look.custom_slot = if is_open { None } else { Some(0) };
        }
        let look = &mut self.look;
        let Some(slot) = &mut look.custom_slot else {
            return;
        };
        ui.dim("Click glyphs of the code page above to rewrite the selected column.");
        let clicked = ui.glyph_row(SHADES, |ui, i| {
            let paper = if i == *slot { [40, 130, 220] } else { PAPER };
            let glyph = look.custom[i].into();
            ui.glyphs(("custom", i), &[(glyph, INK, paper); 1], false)
                .clicked
        });
        if let Some(i) = clicked.iter().position(|clicked| *clicked) {
            *slot = i;
            look.glyph = look.custom[i].into();
        }
        if ui.button("Use Active Glyph For Selected") {
            look.custom[*slot] = glyphs::fallback(look.glyph);
        }
        if ui.button("Reset From Legible") {
            look.custom = spread(RAMPS[0].1);
        }
    }

    pub(crate) fn material_section(&mut self, ui: &mut Ui) {
        if !ui.header("Materials", true) {
            return;
        }
        self.material_arrows(ui, "materials");
        ui.same_line();
        let index = self.editor.material;
        ui.label(&format!("0x{index:02X} ({index}) Elevation ramps"));
        ui.separator();
        ui.dim("DISPLAY ADJUSTMENTS (view only)");
        ui.range("Contrast", &mut self.display.contrast, 0..=15);
        ui.dim("Column 0 = darkest, column 15 = brightest.");
        ui.separator();
        ui.label("Material data");
        let material = self.editor.document.materials[usize::from(index)];
        for (elevation, name) in ELEVATION_NAMES.into_iter().enumerate() {
            ui.label(name);
            ui.same_line();
            let cells = shown_row(&material, elevation, &self.display);
            let response = ui.glyphs(("data", elevation), &cells, false);
            ui.tooltip(&response, || {
                "Preview only. Use the row controls below or Raw Cells for edits.".into()
            });
        }
        self.column_fill(ui);
        for elevation in 0..ELEVATIONS {
            ui.scoped(elevation, |ui| self.row_controls(ui, elevation));
        }
        self.extended_workspace(ui);
        let name = if self.look.raw_cells {
            "Hide Raw Cells"
        } else {
            "Raw Cells"
        };
        if ui.button(&format!("{name}##raw")) {
            self.look.raw_cells = !self.look.raw_cells;
        }
        if self.look.raw_cells {
            self.raw_cells(ui);
        }
    }

    pub(crate) fn material_arrows(&mut self, ui: &mut Ui, name: &str) {
        let step = ui.arrows(name) as i8;
        self.editor.material = self.editor.material.saturating_add_signed(step);
    }

    fn column_fill(&mut self, ui: &mut Ui) {
        ui.dim("Shade-column fill (active glyph for all elevations)");
        ui.label("      ");
        ui.same_line();
        let glyph = self.look.glyph;
        let clicked = ui.glyph_row(SHADES, |ui, shade| {
            let digit = b"0123456789ABCDEF"[shade].into();
            let cell = [(digit, TEXT, [44, 62, 92]); 1];
            let response = ui.glyphs(("column", shade), &cell, false);
            ui.tooltip(&response, || {
                let glyph = glyphs::describe(glyph);
                format!("Fill shade column {shade:X} with active glyph: {glyph}")
            });
            response.clicked
        });
        if let Some(shade) = clicked.iter().position(|clicked| *clicked) {
            self.edit(|material| {
                for elevation in 0..ELEVATIONS {
                    material.set_glyph(elevation, shade, glyph);
                }
            });
        }
    }

    fn row_controls(&mut self, ui: &mut Ui, elevation: usize) {
        let index = usize::from(self.editor.material);
        let material = self.editor.document.materials[index];
        let glyph = self.look.glyph;
        ui.colored(DIM, ELEVATION_NAMES[elevation]);
        ui.same_line();
        let middle = material.glyph(elevation, SHADES / 2);
        let response = ui.glyphs("fill", &[(middle, [255; 3], [0; 3]); 3], false);
        ui.tooltip(&response, || {
            let glyph = glyphs::describe(glyph);
            format!("Apply active glyph across the row.\nCurrent active glyph: {glyph}")
        });
        if response.clicked {
            self.edit(|material| {
                for shade in 0..SHADES {
                    material.set_glyph(elevation, shade, glyph);
                }
            });
        }
        for (name, brighter) in [("Shift <", false), ("Shift >", true)] {
            ui.same_line();
            if ui.button(name) {
                self.edit(|material| material.rotate(elevation, brighter));
            }
        }
        for (name, foreground) in [("FG %", true), ("BG %", false)] {
            let mut percent = material.peak(elevation, foreground);
            let response = ui.slider(name, &mut percent, 0.0..=100.0, 0);
            self.drag_peak(&response, elevation, foreground, percent);
        }
        ui.range(
            "Contrast",
            &mut self.display.row_contrast[elevation],
            0..=15,
        );
    }

    /// Show the material while a slider moves; only its end is a step for undo.
    fn drag_peak(&mut self, slider: &Response, elevation: usize, foreground: bool, percent: f32) {
        let index = usize::from(self.editor.material);
        let document = &mut self.editor.document;
        if slider.pressed || slider.changed && self.look.peak_edit.is_none() {
            let before = document.materials[index];
            self.look.peak_edit = Some(PeakEdit { before, index });
        }
        let Some(PeakEdit { before, index }) = self.look.peak_edit else {
            return;
        };
        if slider.changed {
            let mut material = before;
            let original = &before.cells[elevation];
            material.set_peak(elevation, original, foreground, percent);
            document.preview_material(index, material);
        }
        if slider.released {
            let new = document.materials[index];
            self.look.peak_edit = None;
            if new != before {
                document.preview_material(index, before);
                document.edit_material(index, |material| *material = new);
            }
        }
    }

    fn extended_workspace(&mut self, ui: &mut Ui) {
        let document = &self.editor.document;
        if document.manifest.is_empty() {
            return;
        }
        ui.separator();
        ui.label("Extended Material Workspace");
        let glyph = self.look.glyph;
        ui.dim(&format!("Active GlyphId: {glyph}"));
        let here = document.materials[usize::from(self.editor.material)].extended_count();
        let all: usize = document
            .materials
            .iter()
            .map(Material::extended_count)
            .sum();
        ui.dim(&format!(
            "Extended cells: {here} in this material, {all} in the map"
        ));
        ui.dim(if all > 0 {
            "Saving writes <map>.glyph_profile.json"
        } else {
            "Saving removes <map>.glyph_profile.json (no extended cells)"
        });
        let fill = ui.pick("Fill Material with active GlyphId", false);
        self.glyph_panel.fill = pixels(ui, &fill);
        if fill.clicked {
            self.edit(|material| material.set_glyphs(&[glyph]));
        }
        ui.label("Extended Glyph Presets");
        for (i, preset) in PRESETS.iter().enumerate() {
            let missing = self.editor.document.missing_glyph(preset);
            let cells: Vec<_> = preset
                .glyphs
                .iter()
                .map(|&glyph| (glyph, INK, PAPER))
                .collect();
            let response = ui.disabled_if(missing.is_some(), |ui| {
                ui.wrap(cells.len() as i32);
                ui.glyphs(("preset", i), &cells, false)
            });
            ui.tooltip(&response, || {
                let text = preset.tooltip(missing);
                format!("[{}] {}\n{text}", preset.material, preset.name)
            });
            self.glyph_panel.presets.push(pixels(ui, &response));
            if response.clicked {
                self.edit(|material| material.set_glyphs(preset.glyphs));
            }
        }
    }

    /// The cells of the material to paint on.
    fn raw_cells(&mut self, ui: &mut Ui) {
        let index = usize::from(self.editor.material);
        let material = self.editor.document.materials[index];
        let full = Display::default();
        let mut over = None;
        let mut released = false;
        for (elevation, name) in ELEVATION_NAMES.into_iter().enumerate() {
            ui.label(name);
            ui.same_line();
            let cells = shown_row(&material, elevation, &full);
            ui.glyph_row(SHADES, |ui, shade| {
                let id = ("raw", elevation, shade);
                let response = ui.glyphs(id, &cells[shade..=shade], false);
                let cell = [elevation, shade];
                if ui.is_under_mouse(&response) {
                    over = Some(cell);
                }
                if response.pressed {
                    self.look.ramp_from = Some(cell);
                }
                released |= response.released;
                if response.right_clicked {
                    self.pick_up(&material, cell);
                }
            });
            ui.same_line();
            ui.scoped(elevation, |ui| self.row_buttons(ui, &material, elevation));
        }
        if let (Some(from), Some(to)) = (self.look.ramp_from, over)
            && from != to
        {
            ui.colored(NOTICE, "RAMPING");
        }
        if released && let Some(from) = self.look.ramp_from.take() {
            match over {
                Some(to) if to == from => self.paint_cell(from),
                Some(to) => {
                    let parts = self.look.parts;
                    self.edit(|material| material.ramp(from, to, parts));
                }
                None => {}
            }
        }
        let look = &mut self.look;
        ui.checkbox("Glyph", &mut look.parts.glyph);
        ui.same_line();
        ui.label(&glyphs::describe(look.glyph));
        ui.checkbox("Foreground", &mut look.parts.foreground);
        ui.color_edit("fg", &mut look.foreground);
        ui.checkbox("Background", &mut look.parts.background);
        ui.color_edit("bg", &mut look.background);
    }

    fn pick_up(&mut self, material: &Material, [elevation, shade]: [usize; 2]) {
        let look = &mut self.look;
        let cell = material.cells[elevation][shade];
        if look.parts.glyph {
            look.glyph = material.glyph(elevation, shade);
        }
        if look.parts.foreground {
            look.foreground = cell.fg;
        }
        if look.parts.background {
            look.background = cell.bg;
        }
    }

    fn paint_cell(&mut self, [elevation, shade]: [usize; 2]) {
        let LookPanel {
            parts,
            glyph,
            foreground,
            background,
            ..
        } = self.look;
        self.edit(|material| {
            if parts.glyph {
                material.set_glyph(elevation, shade, glyph);
            }
            let cell = &mut material.cells[elevation][shade];
            if parts.foreground {
                cell.fg = foreground;
            }
            if parts.background {
                cell.bg = background;
            }
        });
    }

    fn row_buttons(&mut self, ui: &mut Ui, material: &Material, elevation: usize) {
        if ui.button("Cp") {
            let row = (material.cells[elevation], material.extended[elevation]);
            self.look.copied_row = Some(row);
        }
        ui.same_line();
        let copied = self.look.copied_row;
        if ui.disabled_if(copied.is_none(), |ui| ui.button("Ps"))
            && let Some((cells, extended)) = copied
        {
            self.edit(|material| {
                material.cells[elevation] = cells;
                material.extended[elevation] = extended;
            });
        }
    }

    pub(crate) fn palette_section(&mut self, ui: &mut Ui) {
        if !ui.header("Palette", false) {
            return;
        }
        let last = self.editor.document.palettes.len() - 1;
        let step = ui.arrows("palettes") as isize;
        self.editor.palette = self.editor.palette.saturating_add_signed(step).min(last);
        let index = self.editor.palette;
        let palette = &self.editor.document.palettes[index];
        let mut colors = palette.colors;
        ui.same_line();
        ui.label(&format!("{}  [{index}]", palette.name));

        let rows = if self.look.all_colors { 16 } else { 1 };
        for y in 0..rows {
            ui.glyph_row(16, |ui, x| {
                let i = x + y * 16;
                let color = colors[i];
                let mark = if i == self.look.color { 0x07 } else { 0x20 };
                let ink = color.map(|v| if v > 127 { 0 } else { 255 });
                let cells = [(mark, ink, color), (0x20, ink, color)];
                if ui.glyphs(i, &cells, false).clicked {
                    self.look.color = i;
                }
            });
        }
        let chosen = self.look.color;
        let name = if self.look.all_colors {
            "Collapse Palette"
        } else {
            "Expand Palette"
        };
        let slider = ui.color_edit(&format!("Selected: {chosen}"), &mut colors[chosen]);
        self.drag_color(&slider, index, colors);
        if ui.button(&format!("{name}##expand")) {
            self.look.all_colors = !self.look.all_colors;
        }

        ui.label("Palette Themes");
        let editor = &mut self.editor;
        let names = THEMES.each_ref().map(|theme| theme.name);
        if let Some(theme) = ui.choices(&names, editor.themes.active()) {
            editor.themes.toggle(&mut editor.document, theme, index);
        }
        if editor.themes.active().is_some() {
            ui.label(if editor.themes.is_modified(&editor.document) {
                "Theme modified"
            } else {
                "Theme applied"
            });
            if ui.button("Revert to Session Start") {
                editor.themes.take_off(&mut editor.document);
            }
        }
    }

    /// Show a color while a slider moves; only its end is a step for undo.
    fn drag_color(&mut self, slider: &Response, index: usize, colors: PaletteColors) {
        let document = &mut self.editor.document;
        if slider.pressed || slider.changed && self.look.color_edit.is_none() {
            self.look.color_edit = Some((index, document.palettes[index].colors));
        }
        if slider.changed {
            document.content.palettes[index].colors = colors;
        }
        if slider.released
            && let Some((index, before)) = self.look.color_edit.take()
        {
            let new = document.palettes[index].colors;
            if new != before {
                document.content.palettes[index].colors = before;
                document.edit_palette(index, |colors| *colors = new);
            }
        }
    }

    pub(crate) fn options_section(&mut self, ui: &mut Ui) {
        if !ui.header("Options", false) {
            return;
        }
        ui.checkbox("Invert colors", &mut self.display.inverted);
        ui.checkbox("Spin", &mut self.tools.spin);
        let reset = ui.pick("Reset", false);
        ui.tooltip(&reset, || {
            "Restore selection and display without changing materials or palettes".into()
        });
        if reset.clicked {
            self.fonts.reset();
            self.editor.palette = 0;
            self.editor.material = 0;
            self.tools.spin = false;
            let palettized = self.display.palettized;
            self.display = Display {
                palettized,
                ..Display::default()
            };
        }
    }
}

/// A row of a material as buttons.
fn shown_row(material: &Material, elevation: usize, display: &Display) -> Vec<(u32, Rgb, Rgb)> {
    let shades = (0..SHADES).map(|shade| display.shade(elevation, shade));
    let cells = shades.map(|shade| {
        let MatCell { fg, bg, .. } = material.cells[elevation][shade];
        let (fg, bg) = if display.inverted { (bg, fg) } else { (fg, bg) };
        (material.glyph(elevation, shade), fg, bg)
    });
    cells.collect()
}
