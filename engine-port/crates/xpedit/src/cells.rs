//! The window in which the cells of a frame are edited.

use asciicker_editor::canvas::Rect;
use asciicker_editor::glyphs::{describe, from_unicode};
use asciicker_editor::widgets::{Key, TEXT, TITLE, Ui};
use asciicker_viewer::Result;
use asciicker_viewer::sheet::{Cell, MAGENTA, Rgb};

use crate::app::Pictures;
use crate::document::Document;
use crate::edit::{Block, ERASED, get, recolor, set, spanning};
use crate::frames::Grid;
use crate::picture::{GLYPH, View};

/// A cell is at most this many pixels wide.
const LARGEST: i32 = 32;
const LOWER_HALF: u32 = 220;
const BLOCKS: [u32; 3] = [LOWER_HALF, 223, 219];
const COMMON: &str = r"@#$%&?*!/\|[]{}<>";
const LINE: Rgb = [0x60; 3];

#[rustfmt::skip]
pub const PALETTE: [Rgb; 16] = [
    [0, 0, 0], [128, 0, 0], [0, 128, 0], [128, 128, 0],
    [0, 0, 128], [128, 0, 128], [0, 128, 128], [192, 192, 192],
    [128, 128, 128], [255, 0, 0], [0, 255, 0], [255, 255, 0],
    [0, 0, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Paint,
    HalfBlock,
    Dropper,
    Select,
    Eraser,
    /// Gives the colors of the brush to all cells of the frame that have the clicked ones.
    Recolor,
}

impl Tool {
    const ALL: [(Self, &str, Option<char>); 6] = [
        (Self::Paint, "Paint (P)", Some('p')),
        (Self::HalfBlock, "Half Block", None),
        (Self::Dropper, "Dropper (D)", Some('d')),
        (Self::Select, "Select (S)", Some('s')),
        (Self::Eraser, "Eraser (E)", Some('e')),
        (Self::Recolor, "Flood Repl", None),
    ];
}

/// What the buttons of the window ask the editor for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Undo,
    Redo,
}

#[derive(Debug)]
pub struct CellEditor {
    id: u32,
    pub angle: usize,
    /// Of the sheet, in frames.
    pub column: usize,
    pub layer: usize,
    pub tool: Tool,
    pub brush: Cell,
    pub selection: Option<Rect>,
    /// Where the selection started.
    corner: [i32; 2],
    /// Whether the tool goes on while the mouse is held.
    is_drawing: bool,
    clipboard: Option<Block>,
    place: Rect,
    /// Where the title was taken, as long as it is dragged.
    dragged: Option<[i32; 2]>,
}

impl CellEditor {
    pub fn new(id: u32, angle: usize, column: usize, layer: usize, place: Rect) -> Self {
        Self {
            id,
            angle,
            column,
            layer,
            tool: Tool::Paint,
            brush: Cell {
                glyph: '@'.into(),
                fg: [255; 3],
                bg: MAGENTA,
            },
            selection: None,
            corner: [0; 2],
            is_drawing: false,
            clipboard: None,
            place,
            dragged: None,
        }
    }

    pub fn place(&self) -> Rect {
        self.place
    }

    pub fn title(&self) -> String {
        format!(
            "Editing Layer {} - A{} F{}",
            self.layer, self.angle, self.column
        )
    }

    /// The cells of the frame in the sheet.
    fn area(&self, grid: &Grid) -> Rect {
        let [w, h] = grid.frame;
        let [x, y] = [self.column * w, self.angle * h];
        let [x, y, w, h] = [x, y, w, h].map(|v| v as i32);
        Rect::new(x, y, w, h)
    }

    /// Returns false if there is no such frame.
    pub fn navigate(&mut self, grid: &Grid, angles: isize, columns: isize) -> bool {
        let angle = self.angle.checked_add_signed(angles);
        let column = self.column.checked_add_signed(columns);
        match (angle, column) {
            (Some(angle), Some(column)) if angle < grid.angles && column < grid.columns => {
                (self.angle, self.column) = (angle, column);
                true
            }
            _ => false,
        }
    }

    pub fn choose_tool(&mut self, tool: Tool) {
        self.tool = tool;
        if tool == Tool::HalfBlock {
            self.brush.glyph = LOWER_HALF;
        }
    }

    /// The mouse went down on a cell of the frame.
    pub fn press(&mut self, document: &mut Document, grid: &Grid, at: [i32; 2]) -> Result<()> {
        let area = self.area(grid);
        let [x, y] = [area.x + at[0], area.y + at[1]];
        let cell = get(&document.sheet().layers[self.layer], x, y);
        self.is_drawing = !matches!(self.tool, Tool::Dropper | Tool::Recolor);
        match self.tool {
            Tool::Select => {
                self.corner = at;
                self.selection = Some(spanning(at, at));
            }
            Tool::Dropper => {
                if let Some(cell) = cell {
                    self.brush = cell;
                }
                self.tool = Tool::Paint;
            }
            Tool::Recolor => {
                if let Some(cell) = cell {
                    let brush = self.brush;
                    document.begin();
                    document.edit_layer(self.layer, |layer| recolor(layer, area, cell, brush))?;
                }
            }
            Tool::Paint | Tool::HalfBlock | Tool::Eraser => {
                document.begin();
                self.draw(document, grid, at)?;
            }
        }
        Ok(())
    }

    /// The mouse moved over a cell of the frame while it is down.
    pub fn drag(&mut self, document: &mut Document, grid: &Grid, at: [i32; 2]) -> Result<()> {
        match self.tool {
            _ if !self.is_drawing => Ok(()),
            Tool::Select => {
                self.selection = Some(spanning(self.corner, at));
                Ok(())
            }
            _ => self.draw(document, grid, at),
        }
    }

    fn draw(&self, document: &mut Document, grid: &Grid, at: [i32; 2]) -> Result<()> {
        let area = self.area(grid);
        let cell = match self.tool {
            Tool::Eraser => ERASED,
            _ => self.brush,
        };
        document.edit_layer(self.layer, |layer| {
            set(layer, area.x + at[0], area.y + at[1], cell);
        })
    }

    pub fn copy(&mut self, document: &Document, grid: &Grid) {
        if let Some(selection) = self.selection {
            let area = self.area(grid);
            let Rect { x, y, w, h } = selection;
            let area = Rect::new(area.x + x, area.y + y, w, h);
            self.clipboard = Some(Block::copy(&document.sheet().layers[self.layer], area));
        }
    }

    /// Put the copied cells where the selection starts, or in the upper left corner.
    pub fn paste(&self, document: &mut Document, grid: &Grid) -> Result<()> {
        let Some(block) = &self.clipboard else {
            return Ok(());
        };
        let area = self.area(grid);
        let start = self.selection.unwrap_or_default();
        let place = Rect::new(
            area.x + start.x,
            area.y + start.y,
            area.w - start.x,
            area.h - start.y,
        );
        document.begin();
        document.edit_layer(self.layer, |layer| block.paste(layer, place))
    }

    /// Returns false if the window was closed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        pictures: &mut Pictures,
        document: &mut Document,
        visible: &[bool],
        grid: &Grid,
        wishes: &mut Vec<Wish>,
    ) -> Result<bool> {
        let name = format!("##cells {}", self.id);
        let mut result = Ok(());
        let open = ui.window(&name, self.place, |ui| {
            result = self.content(ui, pictures, document, visible, grid, wishes);
        });
        let title = format!(" {} ", self.title());
        ui.canvas
            .text(self.place.x + 2, self.place.y, &title, TEXT, Some(TITLE));
        let bar = Rect::new(self.place.x, self.place.y, self.place.w - 5, 1);
        if let Some([x, y]) = ui.grab(&name, bar) {
            let [dx, dy] = *self.dragged.get_or_insert([x - bar.x, y - bar.y]);
            let [columns, rows] = ui.input.size;
            self.place.x = (x - dx).clamp(8 - bar.w, columns - 8);
            self.place.y = (y - dy).clamp(0, rows - 1);
        } else {
            self.dragged = None;
        }
        result.map(|()| open)
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        pictures: &mut Pictures,
        document: &mut Document,
        visible: &[bool],
        grid: &Grid,
        wishes: &mut Vec<Wish>,
    ) -> Result<()> {
        for (label, angles, columns) in [
            ("^ Prev Angle", -1, 0),
            ("v Next Angle", 1, 0),
            ("< Prev Frame", 0, -1),
            ("> Next Frame", 0, 1),
        ] {
            if ui.button(label) {
                self.navigate(grid, angles, columns);
            }
            ui.same_line();
        }
        for (label, wish) in [("Undo", Wish::Undo), ("Redo", Wish::Redo)] {
            ui.same_line();
            if ui.button(label) {
                wishes.push(wish);
            }
        }

        let labels = Tool::ALL.map(|(_, label, _)| label);
        let current = Tool::ALL.iter().position(|(tool, ..)| *tool == self.tool);
        if let Some(chosen) = ui.choices(&labels, current) {
            self.choose_tool(Tool::ALL[chosen].0);
        }
        if ui.button("Copy (C)") {
            self.copy(document, grid);
        }
        ui.same_line();
        if ui.button("Paste (V)") {
            self.paste(document, grid)?;
        }
        ui.same_line();
        ui.dim("Flood Repl replaces all matching FG/BG in the frame");
        self.glyph_choice(ui);
        self.color_choice(ui);
        self.picture(ui, pictures, document, visible, grid)
    }

    fn glyph_choice(&mut self, ui: &mut Ui) {
        ui.label("Char:");
        ui.same_line();
        let mut text = u8::try_from(self.brush.glyph)
            .ok()
            .filter(u8::is_ascii_graphic)
            .map_or_else(String::new, |glyph| char::from(glyph).to_string());
        let before = text.clone();
        ui.text_field("##char", &mut text, 3);
        let typed = text.chars().last().filter(|_| text != before);
        if let Some(glyph) = typed.and_then(from_unicode) {
            self.brush.glyph = glyph.into();
        }
        ui.same_line();
        ui.label(&describe(self.brush.glyph));
        let glyphs: Vec<u32> = COMMON.chars().map(u32::from).chain(BLOCKS).collect();
        self.glyph_buttons(ui, &glyphs);
        if ui.header("All glyphs", false) {
            for row in 0..8 {
                let row: Vec<u32> = (row * 32..row * 32 + 32).collect();
                self.glyph_buttons(ui, &row);
            }
        }
    }

    fn glyph_buttons(&mut self, ui: &mut Ui, glyphs: &[u32]) {
        for (i, &glyph) in glyphs.iter().enumerate() {
            if i > 0 {
                ui.same_line();
            }
            let colors = if glyph == self.brush.glyph {
                (TITLE, TEXT)
            } else {
                (TEXT, TITLE)
            };
            let response = ui.glyphs(("glyph", glyph), &[(glyph, colors.0, colors.1)], false);
            ui.tooltip(&response, || describe(glyph));
            if response.clicked {
                self.brush.glyph = glyph;
            }
        }
    }

    fn color_choice(&mut self, ui: &mut Ui) {
        ui.label("FG");
        ui.same_line();
        ui.swatch(self.brush.fg);
        ui.same_line();
        ui.label("BG");
        ui.same_line();
        ui.swatch(self.brush.bg);
        if ui.header("Colors", false) {
            for (label, color) in [("FG", &mut self.brush.fg), ("BG", &mut self.brush.bg)] {
                pick_color(ui, label, color);
            }
        }
    }

    fn picture(
        &mut self,
        ui: &mut Ui,
        pictures: &mut Pictures,
        document: &mut Document,
        visible: &[bool],
        grid: &Grid,
    ) -> Result<()> {
        let glyph = GLYPH as i32;
        let area = self.area(grid);
        let room = [ui.room() * glyph, ui.rows_left() * glyph];
        let scale = (room[0] / area.w).min(room[1] / area.h);
        let scale = scale.clamp(1, LARGEST);
        let corner = [area.x as usize, area.y as usize];
        let frame = View::of_frame(document.sheet(), visible, corner);
        let size = [area.w * scale, area.h * scale].map(|v| v as usize);
        let [from, part] = [corner, grid.frame].map(|cells| cells.map(|v| v * GLYPH));
        let mut picture = frame.part(from, part, size);
        let step = scale as usize;
        for y in 0..size[1] {
            for x in 0..size[0] {
                if x % step == 0 || y % step == 0 {
                    picture.set(x, y, LINE);
                }
            }
        }
        if let Some(Rect { x, y, w, h }) = self.selection {
            let [x, y, w, h] = [x, y, w, h].map(|v| v * scale);
            picture.frame(Rect::new(x, y, w, h), [255; 3], [4, 4]);
        }
        let response = pictures.show(ui, picture);
        if let (true, Some([x, y])) = (response.held, pictures.mouse(ui, &response)) {
            let at = [x, y].map(|v| v.div_euclid(scale));
            if Rect::new(0, 0, area.w, area.h).contains(at) {
                if response.pressed {
                    self.press(document, grid, at)?;
                } else {
                    self.drag(document, grid, at)?;
                }
            }
        }
        Ok(())
    }

    /// Letters that choose tools, and copy and paste.
    pub fn read_keys(&mut self, ui: &Ui, document: &mut Document, grid: &Grid) -> Result<()> {
        for key in &ui.input.keys {
            let Key::Letter(letter) = key else {
                continue;
            };
            match (ui.input.ctrl, letter) {
                (true, 'c') => self.copy(document, grid),
                (true, 'v') => self.paste(document, grid)?,
                (false, letter) => {
                    let mut tools = Tool::ALL.into_iter();
                    if let Some((tool, ..)) = tools.find(|(_, _, key)| *key == Some(*letter)) {
                        self.choose_tool(tool);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Sliders for a color, and the usual ones to click.
pub fn pick_color(ui: &mut Ui, label: &str, color: &mut Rgb) {
    ui.color_edit(label, color);
    for (i, usual) in PALETTE.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        let cells = [(32, usual, usual); 2];
        if ui.glyphs((label, i), &cells, false).clicked {
            *color = usual;
        }
    }
}
