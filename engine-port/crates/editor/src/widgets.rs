//! Buttons, sliders and lists of the editor. They are drawn anew in each frame, and what they
//! are asked for is their answer; only what is open, scrolled or dragged is remembered.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;

use crate::canvas::{Canvas, Cell, Rect};
use crate::materials::Rgb;

pub const TEXT: Rgb = [215, 215, 215];
pub const DIM: Rgb = [130, 130, 135];
pub const WARNING: Rgb = [255, 90, 80];
pub const NOTICE: Rgb = [255, 190, 90];
const PANEL: Rgb = [22, 24, 32];
pub const TITLE: Rgb = [38, 62, 104];
const BUTTON: Rgb = [44, 62, 92];
const HOVERED: Rgb = [62, 98, 150];
const PRESSED: Rgb = [40, 130, 220];
const FIELD: Rgb = [34, 40, 56];

/// Width of sliders and lists.
const FIELD_WIDTH: i32 = 18;
/// Buttons that are held longer than this click all the time.
const REPEAT_DELAY: f64 = 0.25;
const DOUBLE_CLICK: f64 = 0.3;

const SPACE: u32 = 0x20;
const LEFT: u32 = 0x11;
const RIGHT: u32 = 0x10;
const DOWN: u32 = 0x1f;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Escape,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Reload,
    Letter(char),
}

/// What the mouse and the keyboard do in a frame.
#[derive(Debug, Clone, Default)]
pub struct Input {
    /// In seconds.
    pub time: f64,
    /// Of the window in cells.
    pub size: [i32; 2],
    /// Of a cell in pixels.
    pub cell: [i32; 2],
    /// In pixels, if it is in the window.
    pub mouse: Option<[f32; 2]>,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub wheel: f32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Keys that went down or repeat.
    pub keys: Vec<Key>,
    /// Whether the arrow keys are down: left, right, up, down.
    pub arrows: [bool; 4],
    pub text: String,
}

impl Input {
    pub fn pressed(&self, key: Key) -> bool {
        self.keys.contains(&key)
    }

    /// Of the window in pixels.
    pub fn pixels(&self) -> [f32; 2] {
        [0, 1].map(|i| (self.size[i] * self.cell[i]) as f32)
    }
}

/// What the mouse does with a widget.
#[derive(Debug, Clone, Copy, Default)]
pub struct Response {
    pub rect: Rect,
    pub hovered: bool,
    /// Went down on it in this frame.
    pub pressed: bool,
    /// Went down on it and is not up yet.
    pub held: bool,
    pub clicked: bool,
    pub right_clicked: bool,
    pub double_clicked: bool,
    pub changed: bool,
    /// Was let go after pressing it.
    pub released: bool,
}

#[derive(Debug, Clone, Default)]
struct Region {
    id: u64,
    area: Rect,
    /// The last row of widgets.
    row: Rect,
    same_line: bool,
}

#[derive(Debug, Clone)]
struct TextEdit {
    id: u64,
    text: Vec<char>,
    cursor: usize,
}

#[derive(Debug, Default)]
pub struct Ui {
    pub canvas: Canvas,
    pub input: Input,
    before: Input,
    /// Someone else drags the mouse.
    mouse_taken: bool,
    /// What the left button went down on, and when.
    active: Option<(u64, f64)>,
    last_click: Option<(u64, f64)>,
    open: HashMap<u64, bool>,
    scroll: HashMap<u64, i32>,
    editing: Option<TextEdit>,
    /// The panels of this and of the last frame, the upper ones last.
    layers: Vec<(u64, Rect)>,
    old_layers: Vec<(u64, Rect)>,
    layer: u64,
    /// Only this layer reacts.
    pub modal: Option<&'static str>,
    region: Region,
    outer: Vec<(Region, Rect)>,
    scope: u64,
    disabled: bool,
    tooltip: Option<String>,
}

fn hash(scope: u64, name: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    (scope, name).hash(&mut hasher);
    hasher.finish()
}

/// What is shown of a label: the part before `##`, which makes others different.
fn shown(label: &str) -> &str {
    label.split("##").next().unwrap_or(label)
}

fn width(text: &str) -> i32 {
    text.chars().count() as i32
}

impl Ui {
    pub fn begin(&mut self, input: Input, mouse_taken: bool) {
        self.before = std::mem::replace(&mut self.input, input);
        self.canvas = Canvas::new(self.input.size);
        self.mouse_taken = mouse_taken;
        self.old_layers = std::mem::take(&mut self.layers);
        self.tooltip = None;
    }

    pub fn end(&mut self) {
        if !self.input.left {
            self.active = None;
        }
        if let (Some(tip), Some([x, y])) = (self.tooltip.take(), self.mouse_cell()) {
            let lines: Vec<&str> = tip.lines().collect();
            let w = lines.iter().map(|line| width(line)).max().unwrap_or(0) + 2;
            let [columns, rows] = self.canvas.size();
            let x = (x + 2).min(columns - w).max(0);
            let y = if y + 1 + lines.len() as i32 > rows {
                y - lines.len() as i32
            } else {
                y + 1
            };
            for (y, line) in (y..).zip(lines) {
                self.blank(Rect::new(x, y, w, 1), [70, 66, 40]);
                self.canvas.text(x + 1, y, line, [255, 250, 220], None);
            }
        }
    }

    /// Whether the mouse is not for the map.
    pub fn has_mouse(&self) -> bool {
        let over = |mouse| self.layers.iter().any(|(_, rect)| rect.contains(mouse));
        self.active.is_some() || self.modal.is_some() || self.mouse_cell().is_some_and(over)
    }

    /// Whether the keys are not for the map.
    pub fn has_keyboard(&self) -> bool {
        self.editing.is_some() || self.modal.is_some()
    }

    fn mouse_cell(&self) -> Option<[i32; 2]> {
        let cell = self.input.cell;
        let mouse = self.input.mouse?;
        Some([0, 1].map(|i| (mouse[i] / cell[i] as f32).floor() as i32))
    }

    fn blank(&mut self, rect: Rect, bg: Rgb) {
        let cell = Cell {
            glyph: SPACE,
            fg: TEXT,
            bg: Some(bg),
        };
        self.canvas.fill(rect, cell);
    }

    /// Give the same labels in different places their own state.
    pub fn scoped<T>(&mut self, name: impl Hash, content: impl FnOnce(&mut Self) -> T) -> T {
        let inner = hash(self.scope, name);
        let outer = std::mem::replace(&mut self.scope, inner);
        let result = content(self);
        self.scope = outer;
        result
    }

    /// Show something that can not be used.
    pub fn disabled_if<T>(&mut self, disabled: bool, content: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.disabled;
        self.disabled |= disabled;
        let result = content(self);
        self.disabled = outer;
        result
    }

    /// A panel that covers the map.
    pub fn panel(&mut self, name: &'static str, rect: Rect, content: impl FnOnce(&mut Self)) {
        let id = hash(0, name);
        self.layers.push((id, rect));
        self.layer = id;
        self.canvas.clip = Rect::new(0, 0, self.canvas.size()[0], self.canvas.size()[1]);
        self.blank(rect, PANEL);
        self.scrolled(name, rect, content);
        self.layer = 0;
    }

    /// A panel with a frame and a title. Returns false if it was closed.
    pub fn window(&mut self, name: &str, rect: Rect, content: impl FnOnce(&mut Self)) -> bool {
        let id = hash(0, name);
        self.layers.push((id, rect));
        self.layer = id;
        self.canvas.clip = Rect::new(0, 0, self.canvas.size()[0], self.canvas.size()[1]);
        self.blank(rect, PANEL);
        self.canvas.frame(rect, TEXT, PANEL);
        self.canvas.text(
            rect.x + 2,
            rect.y,
            &format!(" {} ", shown(name)),
            TEXT,
            Some(TITLE),
        );
        let close = Rect::new(rect.x + rect.w - 5, rect.y, 3, 1);
        let response = self.interact(close, hash(id, "close"));
        let bg = self.button_color(&response, false);
        self.canvas.text(close.x, close.y, "[x]", TEXT, Some(bg));
        self.scrolled(name, rect.inner(), content);
        self.layer = 0;
        !response.clicked
    }

    /// Content that may be higher than its place.
    fn scrolled(&mut self, name: impl Hash, area: Rect, content: impl FnOnce(&mut Self)) {
        let id = hash(self.scope, name);
        let scroll = self.scroll.get(&id).copied().unwrap_or(0);
        let inner = Rect {
            w: area.w - 1,
            ..area
        };
        let region = Region {
            id,
            area: inner,
            row: Rect::new(inner.x, inner.y - scroll, 0, 0),
            same_line: false,
        };
        let outer = std::mem::replace(&mut self.region, region);
        let clip = self.canvas.clip;
        self.canvas.clip = clip.common(&inner);
        self.outer.push((outer, clip));
        self.scoped(id, content);

        let row = self.region.row;
        let height = row.y + row.h - (area.y - scroll);
        let farthest = (height - area.h).max(0);
        let mut new = scroll;
        let hovered = self.mouse_over(area, clip);
        if hovered && self.input.wheel != 0.0 {
            new -= (3.0 * self.input.wheel).round() as i32;
            // The area around it stays.
            self.input.wheel = 0.0;
        }
        self.canvas.clip = clip;
        if farthest > 0 {
            let bar = Rect::new(area.x + area.w - 1, area.y, 1, area.h);
            let response = self.interact(bar, hash(id, "bar"));
            let size = (area.h * area.h / height).max(1);
            if response.held
                && let Some([_, y]) = self.mouse_cell()
            {
                new = (y - area.y - size / 2) * farthest / (area.h - size).max(1);
            }
            new = new.clamp(0, farthest);
            self.blank(bar, FIELD);
            let at = area.y + (area.h - size) * new / farthest;
            self.blank(Rect::new(bar.x, at, 1, size), HOVERED);
        }
        self.scroll.insert(id, new.clamp(0, farthest));
        if let Some((outer, _)) = self.outer.pop() {
            self.region = outer;
        }
    }

    /// A list of its own height in a panel.
    pub fn list(&mut self, name: impl Hash, rows: i32, content: impl FnOnce(&mut Self)) {
        let area = self.place(self.room(), rows);
        self.blank(area, FIELD);
        self.scrolled(name, area, content);
    }

    /// Cells to the right of the start of a line.
    pub fn room(&self) -> i32 {
        self.region.area.w
    }

    /// Rows below the last one.
    pub fn rows_left(&self) -> i32 {
        let Region { area, row, .. } = &self.region;
        (area.y + area.h - row.y - row.h).max(1)
    }

    pub fn same_line(&mut self) {
        self.region.same_line = true;
    }

    /// Continue the line if there is room for something.
    pub fn wrap(&mut self, w: i32) {
        let Region { area, row, .. } = &self.region;
        self.region.same_line = row.w > 0 && row.x + row.w + 1 + w <= area.x + area.w;
    }

    fn place(&mut self, w: i32, h: i32) -> Rect {
        let Region {
            area,
            row,
            same_line,
            ..
        } = &mut self.region;
        let rect = if std::mem::take(same_line) {
            Rect::new(row.x + row.w + 1, row.y, w, h)
        } else {
            Rect::new(area.x, row.y + row.h, w, h)
        };
        let h = if rect.y == row.y { h.max(row.h) } else { h };
        *row = Rect { h, ..rect };
        rect
    }

    /// Put the next widget beside the last one without a gap.
    fn close_up(&mut self) {
        self.region.row.w -= 1;
        self.region.same_line = true;
    }

    fn mouse_over(&self, rect: Rect, clip: Rect) -> bool {
        let Some(mouse) = self.mouse_cell() else {
            return false;
        };
        let mut above = self.old_layers.iter().rev();
        let top = above.find(|(_, rect)| rect.contains(mouse));
        let is_top = top.is_none_or(|(id, _)| *id == self.layer);
        let allowed = self.modal.is_none_or(|modal| self.layer == hash(0, modal));
        !self.mouse_taken && is_top && allowed && rect.common(&clip).contains(mouse)
    }

    fn interact(&mut self, rect: Rect, id: u64) -> Response {
        let over = !self.disabled && self.mouse_over(rect, self.canvas.clip);
        let is_free = self.active.is_none_or(|(active, _)| active == id);
        let mut response = Response {
            rect,
            hovered: over && is_free,
            ..Response::default()
        };
        if response.hovered && self.input.left && !self.before.left {
            self.active = Some((id, self.input.time));
            response.pressed = true;
            let before = self.last_click.replace((id, self.input.time));
            response.double_clicked = before
                .is_some_and(|(last, time)| last == id && self.input.time - time < DOUBLE_CLICK);
        }
        response.held = self.active.is_some_and(|(active, _)| active == id);
        response.released = response.held && !self.input.left;
        response.clicked = response.released && over;
        response.right_clicked = response.hovered && self.input.right && !self.before.right;
        response
    }

    fn button_color(&self, response: &Response, selected: bool) -> Rgb {
        if response.held {
            PRESSED
        } else if response.hovered {
            HOVERED
        } else if selected {
            [30, 100, 170]
        } else {
            BUTTON
        }
    }

    fn color(&self, color: Rgb) -> Rgb {
        if self.disabled {
            color.map(|v| v / 2)
        } else {
            color
        }
    }

    /// Something to read while the mouse is over a widget.
    pub fn tooltip(&mut self, response: &Response, text: impl FnOnce() -> String) {
        if response.hovered {
            self.tooltip = Some(text());
        }
    }

    pub fn colored(&mut self, color: Rgb, text: &str) {
        for line in text.lines() {
            let rect = self.place(width(line), 1);
            let color = self.color(color);
            self.canvas.text(rect.x, rect.y, line, color, None);
        }
    }

    pub fn label(&mut self, text: &str) {
        self.colored(TEXT, text);
    }

    pub fn dim(&mut self, text: &str) {
        self.wrapped(DIM, text);
    }

    pub fn wrapped(&mut self, color: Rgb, text: &str) {
        let mut line = String::new();
        for word in text.split(' ') {
            if !line.is_empty() && width(&line) + 1 + width(word) > self.room() {
                self.colored(color, &std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line += word;
        }
        self.colored(color, &line);
    }

    pub fn separator(&mut self) {
        let rect = self.place(self.room(), 1);
        for x in rect.x..rect.x + rect.w {
            let cell = Cell {
                glyph: 196,
                fg: [60, 66, 84],
                bg: None,
            };
            self.canvas.put(x, rect.y, cell);
        }
    }

    /// Several glyphs that are one button.
    pub fn glyphs(
        &mut self,
        name: impl Hash,
        cells: &[(u32, Rgb, Rgb)],
        selected: bool,
    ) -> Response {
        let rect = self.place(cells.len() as i32 + 2 * i32::from(selected), 1);
        let response = self.interact(rect, hash(self.scope, name));
        let mut x = rect.x;
        if selected {
            self.canvas.text(x, rect.y, "[", [255; 3], Some(PRESSED));
            self.canvas
                .text(x + rect.w - 1, rect.y, "]", [255; 3], Some(PRESSED));
            x += 1;
        }
        for &(glyph, fg, bg) in cells {
            let (fg, bg) = if response.hovered { (bg, fg) } else { (fg, bg) };
            let (fg, bg) = (self.color(fg), Some(self.color(bg)));
            self.canvas.put(x, rect.y, Cell { glyph, fg, bg });
            x += 1;
        }
        response
    }

    /// Glyphs side by side, each a button of its own.
    pub fn glyph_row<T>(
        &mut self,
        count: usize,
        mut show: impl FnMut(&mut Self, usize) -> T,
    ) -> Vec<T> {
        let mut results = Vec::new();
        for i in 0..count {
            if i > 0 {
                self.close_up();
            }
            results.push(show(self, i));
        }
        results
    }

    pub fn pick(&mut self, label: &str, selected: bool) -> Response {
        let text = format!(" {} ", shown(label));
        let rect = self.place(width(&text), 1);
        let response = self.interact(rect, hash(self.scope, label));
        let bg = self.button_color(&response, selected);
        let (fg, bg) = (self.color(TEXT), self.color(bg));
        self.canvas.text(rect.x, rect.y, &text, fg, Some(bg));
        response
    }

    pub fn button(&mut self, label: &str) -> bool {
        self.pick(label, false).clicked
    }

    /// Buttons in as many lines as they need. Returns the one that was clicked.
    pub fn choices(&mut self, labels: &[&str], selected: Option<usize>) -> Option<usize> {
        let mut clicked = None;
        for (i, label) in labels.iter().enumerate() {
            if i > 0 {
                self.wrap(width(shown(label)) + 2);
            }
            if self.pick(label, selected == Some(i)).clicked {
                clicked = Some(i);
            }
        }
        clicked
    }

    /// Clicks again and again while it is held.
    pub fn repeating(&mut self, label: &str) -> bool {
        let response = self.pick(label, false);
        self.repeats(&response)
    }

    fn repeats(&self, response: &Response) -> bool {
        let since = self.active.map_or(self.input.time, |(_, since)| since);
        response.clicked
            || response.held && response.hovered && self.input.time - since > REPEAT_DELAY
    }

    /// Two arrows. Returns -1, 0 or 1.
    pub fn arrows(&mut self, name: &str) -> i32 {
        self.scoped(name, |ui| {
            let mut step = 0;
            for (glyph, by) in [(LEFT, -1), (RIGHT, 1)] {
                let response = ui.glyphs(by, &[(SPACE, TEXT, BUTTON); 3], false);
                let Rect { x, y, .. } = response.rect;
                let bg = ui.button_color(&response, false);
                ui.blank(response.rect, bg);
                let (fg, bg) = (TEXT, Some(bg));
                ui.canvas.put(x + 1, y, Cell { glyph, fg, bg });
                if ui.repeats(&response) {
                    step = by;
                }
                if by < 0 {
                    ui.same_line();
                }
            }
            step
        })
    }

    pub fn checkbox(&mut self, label: &str, value: &mut bool) -> Response {
        let rect = self.place(width(shown(label)) + 4, 1);
        let mut response = self.interact(rect, hash(self.scope, label));
        if response.clicked {
            *value = !*value;
            response.changed = true;
        }
        let bg = Some(self.button_color(&response, false));
        let mark = if *value { "[x]" } else { "[ ]" };
        self.canvas.text(rect.x, rect.y, mark, TEXT, bg);
        self.canvas
            .text(rect.x + 4, rect.y, shown(label), self.color(TEXT), None);
        response
    }

    /// Whether what is below a title is open.
    pub fn header(&mut self, label: &str, open_first: bool) -> bool {
        let rect = self.place(self.room(), 1);
        let id = hash(self.scope, label);
        let response = self.interact(rect, id);
        let open = self.open.entry(id).or_insert(open_first);
        *open ^= response.clicked;
        let open = *open;
        self.blank(rect, if response.hovered { HOVERED } else { TITLE });
        let arrow = Cell {
            glyph: if open { DOWN } else { RIGHT },
            fg: TEXT,
            bg: None,
        };
        self.canvas.put(rect.x, rect.y, arrow);
        self.canvas
            .text(rect.x + 2, rect.y, shown(label), [255; 3], None);
        open
    }

    /// A line of a list.
    pub fn row(&mut self, name: impl Hash, text: &str, color: Rgb, selected: bool) -> Response {
        let rect = self.place(self.room(), 1);
        let response = self.interact(rect, hash(self.scope, name));
        if selected || response.hovered {
            let bg = self.button_color(&response, selected);
            self.blank(rect, bg);
        }
        self.canvas.text(rect.x, rect.y, text, color, None);
        response
    }

    /// Many lines of a list, of which only the visible ones are drawn.
    pub fn rows(&mut self, count: usize, mut show: impl FnMut(&mut Self, usize)) {
        let Region { row, .. } = &self.region;
        let (first, clip) = (row.y + row.h, self.canvas.clip);
        let above = (clip.y - first).clamp(0, count as i32);
        let below = (clip.y + clip.h - first).clamp(above, count as i32);
        self.place(0, above);
        for i in above..below {
            show(self, i as usize);
        }
        self.place(0, count as i32 - below);
    }

    /// One of several names, which show up below when it is clicked.
    pub fn combo(&mut self, label: &str, value: &mut usize, names: &[&str]) -> bool {
        let id = hash(self.scope, label);
        let rect = self.place(FIELD_WIDTH, 1);
        let response = self.interact(rect, id);
        let mut open = self.open.get(&id).copied().unwrap_or(false) ^ response.clicked;
        let bg = if response.hovered { HOVERED } else { FIELD };
        self.blank(rect, bg);
        let name = names.get(*value).copied().unwrap_or("");
        self.canvas.text(rect.x + 1, rect.y, name, TEXT, None);
        let arrow = Cell {
            glyph: DOWN,
            fg: TEXT,
            bg: None,
        };
        self.canvas.put(rect.x + rect.w - 2, rect.y, arrow);
        self.same_line();
        self.label(shown(label));
        let mut changed = false;
        if open {
            self.list(label, names.len().min(12) as i32, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.row(i, &format!(" {name}"), TEXT, i == *value).clicked {
                        changed = *value != i;
                        *value = i;
                        open = false;
                    }
                }
            });
        }
        self.open.insert(id, open);
        changed
    }

    /// A line of text to edit. Returns true when Enter ends it.
    pub fn text_field(&mut self, label: &str, text: &mut String, w: i32) -> bool {
        let id = hash(self.scope, label);
        let rect = self.place(w, 1);
        let response = self.interact(rect, id);
        self.edit_text(id, &response, text)
    }

    fn edit_text(&mut self, id: u64, response: &Response, text: &mut String) -> bool {
        let rect = response.rect;
        let clicked_elsewhere = self.input.left && !self.before.left && !response.pressed;
        let mut edit = self.editing.take_if(|edit| edit.id == id);
        if response.pressed && edit.is_none() {
            let text: Vec<char> = text.chars().collect();
            let cursor = text.len();
            edit = Some(TextEdit { id, text, cursor });
        }
        self.blank(rect, if edit.is_some() { [20, 46, 80] } else { FIELD });
        let Some(mut edit) = edit else {
            let first = (width(text) - rect.w + 1).max(0) as usize;
            let end: String = text.chars().skip(first).collect();
            self.canvas.text(rect.x, rect.y, &end, TEXT, None);
            return false;
        };
        let first = (edit.cursor as i32 - rect.w + 1).max(0) as usize;
        if response.held
            && let Some([x, _]) = self.mouse_cell()
        {
            edit.cursor = (first + (x - rect.x).max(0) as usize).min(edit.text.len());
        }
        for letter in self.input.text.chars().filter(|c| !c.is_control()) {
            edit.text.insert(edit.cursor, letter);
            edit.cursor += 1;
        }
        let mut done = clicked_elsewhere;
        let mut entered = false;
        for key in &self.input.keys {
            match key {
                Key::Left => edit.cursor = edit.cursor.saturating_sub(1),
                Key::Right => edit.cursor = (edit.cursor + 1).min(edit.text.len()),
                Key::Home => edit.cursor = 0,
                Key::End => edit.cursor = edit.text.len(),
                Key::Backspace if edit.cursor > 0 => {
                    edit.cursor -= 1;
                    edit.text.remove(edit.cursor);
                }
                Key::Delete if edit.cursor < edit.text.len() => {
                    edit.text.remove(edit.cursor);
                }
                Key::Enter => (done, entered) = (true, true),
                Key::Escape => done = true,
                _ => {}
            }
        }
        *text = edit.text.iter().collect();
        let first = (edit.cursor as i32 - rect.w + 1).max(0) as usize;
        let end: String = edit.text[first..].iter().take(rect.w as usize).collect();
        self.canvas.text(rect.x, rect.y, &end, [255; 3], None);
        let cursor = Cell {
            glyph: edit.text.get(edit.cursor).map_or(SPACE, |&c| c.into()),
            fg: PANEL,
            bg: Some(TEXT),
        };
        self.canvas
            .put(rect.x + (edit.cursor - first) as i32, rect.y, cursor);
        if !done {
            self.editing = Some(edit);
        }
        entered
    }

    /// A number to drag, or to type after a click with Ctrl.
    pub fn slider(
        &mut self,
        label: &str,
        value: &mut f32,
        range: RangeInclusive<f32>,
        digits: usize,
    ) -> Response {
        let shown_value = format!("{value:.digits$}");
        self.number(label, value, range, shown_value)
    }

    pub fn int_slider(
        &mut self,
        label: &str,
        value: &mut i32,
        range: RangeInclusive<i32>,
    ) -> Response {
        let mut number = *value as f32;
        let range = *range.start() as f32..=*range.end() as f32;
        let response = self.number(label, &mut number, range, value.to_string());
        if response.changed {
            *value = number.round() as i32;
        }
        response
    }

    fn number(
        &mut self,
        label: &str,
        value: &mut f32,
        range: RangeInclusive<f32>,
        shown_value: String,
    ) -> Response {
        let id = hash(self.scope, label);
        let rect = self.place(FIELD_WIDTH, 1);
        let mut response = self.interact(rect, id);
        let is_edited = self.editing.as_ref().is_some_and(|edit| edit.id == id);
        if is_edited || response.pressed && self.input.ctrl {
            let mut text = shown_value;
            if self.edit_text(id, &response, &mut text)
                && let Ok(new) = text.trim().parse::<f32>()
                && !new.is_nan()
            {
                *value = new.clamp(*range.start(), *range.end());
                (response.changed, response.released) = (true, true);
            }
        } else {
            let span = range.end() - range.start();
            if response.held
                && self.input.left
                && let Some([x, _]) = self.input.mouse
            {
                let cell = self.input.cell[0] as f32;
                let part = (x - rect.x as f32 * cell) / (rect.w as f32 * cell - 1.0);
                let new = range.start() + part.clamp(0.0, 1.0) * span;
                response.changed = new != *value;
                *value = new;
            }
            let part = if span > 0.0 {
                ((*value - range.start()) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.blank(rect, FIELD);
            let filled = (part * rect.w as f32).round() as i32;
            let bg = self.button_color(&response, false);
            self.blank(Rect { w: filled, ..rect }, bg);
            let x = rect.x + (rect.w - width(&shown_value)) / 2;
            let fg = self.color([255; 3]);
            self.canvas.text(x, rect.y, &shown_value, fg, None);
        }
        self.same_line();
        self.label(shown(label));
        response
    }

    /// The lowest and the highest number of a range.
    pub fn range(&mut self, label: &str, values: &mut [i32; 2], limits: RangeInclusive<i32>) {
        let [low, high] = *values;
        self.int_slider(
            &format!("{label} min"),
            &mut values[0],
            *limits.start()..=high,
        );
        self.int_slider(&format!("{label} max"), &mut values[1], low..=*limits.end());
        if values[0] > values[1] {
            values[1] = values[0];
        }
    }

    /// Cells that something else has drawn, by rows.
    pub fn picture(&mut self, w: i32, h: i32, cells: &[Cell]) -> Response {
        let rect = self.place(w, h);
        self.blank(rect, [0; 3]);
        for (i, cell) in cells.iter().take((w * h) as usize).enumerate() {
            let i = i as i32;
            self.canvas.put(rect.x + i % w, rect.y + i / w, *cell);
        }
        self.interact(rect, hash(self.scope, "picture"))
    }

    /// Where the mouse is while it holds a part of a window that was just drawn.
    pub fn grab(&mut self, name: &str, rect: Rect) -> Option<[i32; 2]> {
        let layer = std::mem::replace(&mut self.layer, self.layers.last().map_or(0, |l| l.0));
        let clip = std::mem::replace(&mut self.canvas.clip, rect);
        let response = self.interact(rect, hash(0, name));
        self.canvas.clip = clip;
        self.layer = layer;
        self.mouse_cell().filter(|_| response.held)
    }

    /// Whether the mouse is over a widget, also if it holds another one.
    pub fn is_under_mouse(&self, response: &Response) -> bool {
        let place = response.rect.common(&self.canvas.clip);
        self.mouse_cell().is_some_and(|mouse| place.contains(mouse))
    }

    /// Whether the mouse went down there in this frame, no matter on which panel.
    pub fn pressed_inside(&self, rect: Rect) -> bool {
        let pressed = self.input.left && !self.before.left;
        pressed && self.mouse_cell().is_some_and(|mouse| rect.contains(mouse))
    }

    /// Whether the mouse went down in this frame, but not there.
    pub fn pressed_outside(&self, rect: Rect) -> bool {
        let pressed = self.input.left && !self.before.left;
        pressed && !self.mouse_cell().is_some_and(|mouse| rect.contains(mouse))
    }

    pub fn swatch(&mut self, color: Rgb) {
        let rect = self.place(3, 1);
        self.blank(rect, color);
    }

    /// Red, green and blue of a color.
    pub fn color_edit(&mut self, label: &str, color: &mut Rgb) -> Response {
        let mut all = Response::default();
        self.swatch(*color);
        self.same_line();
        self.label(&format!(
            "{} #{:02X}{:02X}{:02X}",
            shown(label),
            color[0],
            color[1],
            color[2]
        ));
        for (name, part) in ["R", "G", "B"].into_iter().zip(color) {
            let mut value = i32::from(*part);
            let response = self.int_slider(&format!("{name}##{label}"), &mut value, 0..=255);
            *part = value as u8;
            all.pressed |= response.pressed;
            all.changed |= response.changed;
            all.released |= response.released;
        }
        all
    }

    pub fn tabs(&mut self, names: &[&str], selected: &mut usize) {
        if let Some(clicked) = self.choices(names, Some(*selected)) {
            *selected = clicked;
            self.scroll.remove(&self.region.id);
        }
    }
}
