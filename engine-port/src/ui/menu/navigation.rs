//! Moves through a menu and draws it, for the main menu and the menu within the game.
//! Port of `MainMenuContext` in C++ `mainmenu.cpp` and of `Game::PaintMenu`,
//! `Game::HitMenu` and `Game::MenuKeyb` and its likes.

use crate::input::{Phase, ScreenInput, ScreenKey};
use crate::ui::{Font1, FontSkin, FontStyle, UiCells, color, icon};

use super::tree::{Command, Field, Item, ItemKind};

/// Columns to the right of the labels.
const RIGHT: i32 = 5;
const LABEL_HEIGHT: i32 = 4;
const GLYPH_HEIGHT: i32 = 5;
const ITEM_STEP: i32 = LABEL_HEIGHT + 1;
const TITLE_STEP: i32 = LABEL_HEIGHT + 2;
const WHEEL_STEP: i32 = 5;
/// Width of a list of keys, and of what is before the explanation.
const KEYS_WIDTH: i32 = 36;
const KEYS_COLUMN: i32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Has always an open level.
    Main,
    /// Closes when something beside it is touched.
    Game,
}

impl Style {
    /// Row of the title, from the top.
    fn margin(self) -> i32 {
        match self {
            Style::Main => 15,
            Style::Game => 10,
        }
    }
}

/// What the input led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    /// Another level is shown.
    Changed,
    Do(Command),
    /// Only with [`Style::Game`].
    Close,
}

/// What is shown at the moment.
pub enum Level<'a> {
    Items(&'a [Item]),
    Keys(&'a [(&'a str, &'a str)]),
    Text(Field),
}

/// The mouse button or finger that is down.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    id: usize,
    on_title: bool,
    /// Row, without the scrolling at that time.
    y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Title,
    Item(usize),
    Nothing,
}

#[derive(Debug, Clone)]
pub struct Menu {
    style: Style,
    /// The selected item of every level, the last one is shown. Mouse and fingers
    /// select nothing.
    selected: Vec<Option<usize>>,
    /// What keys and gamepad continue from when nothing is selected.
    remembered: usize,
    held: Option<Held>,
    scroll: i32,
    /// Follows `scroll` by one row per frame.
    shown_scroll: i32,
    /// Scroll to the selected item with the next frame.
    follow: bool,
}

impl Menu {
    pub fn new(style: Style, highlight: bool) -> Self {
        Self {
            style,
            selected: vec![highlight.then_some(0)],
            remembered: 0,
            held: None,
            scroll: 0,
            shown_scroll: 0,
            follow: false,
        }
    }

    /// The selected items from the first level to the one that is shown.
    pub fn selected(&self) -> &[Option<usize>] {
        &self.selected
    }

    /// Where it is scrolled to, and how far it is.
    pub fn scroll(&self) -> [i32; 2] {
        [self.scroll, self.shown_scroll]
    }

    /// Scroll at once.
    pub fn jump(&mut self, scroll: i32) {
        (self.scroll, self.shown_scroll) = (scroll, scroll);
    }

    /// Title and content of the level that is shown.
    pub fn level<'a>(&self, root: &'a [Item]) -> (Option<&'a str>, Level<'a>) {
        let mut title = (self.style == Style::Game).then_some("MENU");
        let mut level = Level::Items(root);
        let parents = &self.selected[..self.selected.len() - 1];
        for i in parents.iter().flatten() {
            let Level::Items(items) = level else { break };
            let item = &items[*i];
            title = Some(&item.label);
            level = match &item.kind {
                ItemKind::Menu(items) => Level::Items(items),
                ItemKind::Keys(keys) => Level::Keys(keys),
                ItemKind::Text(field) => Level::Text(*field),
                ItemKind::Action(_) | ItemKind::Switch(..) => break,
            };
        }
        (title, level)
    }

    /// Take an input. `size` is that of the grid.
    pub fn input(&mut self, root: &[Item], size: [i32; 2], input: ScreenInput) -> Option<Reaction> {
        use ScreenKey::*;
        match input {
            ScreenInput::Pointer { id, phase, cell } => self.pointer(root, size, id, phase, cell),
            _ if self.held.is_some() => None,
            ScreenInput::Wheel(direction) => {
                self.scroll_to(root, size, self.scroll - WHEEL_STEP * direction);
                None
            }
            ScreenInput::Key(key) => self.key(root, size, key),
            ScreenInput::Char(b'\\' | b'|') => self.key(root, size, Escape),
            ScreenInput::PadButton { button, down: true } => match button {
                0 => self.key(root, size, Enter),
                6 => self.key(root, size, Escape),
                11 => self.key(root, size, Up),
                12 => self.key(root, size, Down),
                13 => self.key(root, size, Left),
                14 => self.key(root, size, Right),
                _ => None,
            },
            _ => None,
        }
    }

    fn current(&mut self) -> &mut Option<usize> {
        self.selected.last_mut().unwrap()
    }

    fn key(&mut self, root: &[Item], size: [i32; 2], key: ScreenKey) -> Option<Reaction> {
        use ScreenKey::*;
        match key {
            Escape => return self.leave(),
            Left | Backspace => {
                self.follow = true;
                return self.back();
            }
            _ => {}
        }
        let Level::Items(items) = self.level(root).1 else {
            match key {
                Up => self.scroll_to(root, size, self.scroll - WHEEL_STEP),
                Down => self.scroll_to(root, size, self.scroll + WHEEL_STEP),
                PageUp => self.scroll_to(root, size, 0),
                PageDown => self.scroll_to(root, size, i32::MAX),
                _ => {}
            }
            return None;
        };
        let last = items.len().checked_sub(1)?;
        let Some(i) = *self.current() else {
            if matches!(key, Up | Down | Right | Enter) {
                self.follow |= matches!(key, Up | Down);
                *self.current() = Some(self.remembered.min(last));
            }
            return None;
        };
        match key {
            Up | Down => {
                self.follow = true;
                self.remembered = match key {
                    Up => i.saturating_sub(1),
                    _ => (i + 1).min(last),
                };
                *self.current() = Some(self.remembered);
                None
            }
            Right | Enter => {
                let is_level = !matches!(items[i].kind, ItemKind::Action(_) | ItemKind::Switch(..));
                if key == Right && !is_level {
                    return None;
                }
                self.follow = true;
                self.activate(&items[i], Some(0))
            }
            _ => None,
        }
    }

    /// Open or carry out an item. `next` will be selected in the new level.
    fn activate(&mut self, item: &Item, next: Option<usize>) -> Option<Reaction> {
        match item.kind {
            ItemKind::Action(Command::Back) => self.back(),
            ItemKind::Action(command) | ItemKind::Switch(_, command) => Some(Reaction::Do(command)),
            _ => {
                self.selected.push(next);
                self.remembered = 0;
                (self.scroll, self.shown_scroll) = (0, 0);
                Some(Reaction::Changed)
            }
        }
    }

    /// To the level above.
    pub fn back(&mut self) -> Option<Reaction> {
        if self.selected.len() == 1 {
            return (self.style == Style::Game).then_some(Reaction::Close);
        }
        self.selected.pop();
        self.remembered = self.current().unwrap_or(0);
        Some(Reaction::Changed)
    }

    /// Close it, or go to the first level.
    fn leave(&mut self) -> Option<Reaction> {
        if self.style == Style::Game {
            return Some(Reaction::Close);
        }
        let was_deep = self.selected.len() > 1;
        *self = Self::new(Style::Main, true);
        was_deep.then_some(Reaction::Changed)
    }

    fn pointer(
        &mut self,
        root: &[Item],
        size: [i32; 2],
        id: usize,
        phase: Phase,
        cell: [i32; 2],
    ) -> Option<Reaction> {
        if self.held.is_some_and(|held| held.id != id) {
            return None;
        }
        match phase {
            Phase::Begin => {
                let hit = self.hit(root, size, cell);
                self.held = Some(Held {
                    id,
                    on_title: hit == Hit::Title,
                    y: cell[1] - self.scroll,
                });
                if hit == Hit::Nothing
                    && self.style == Style::Game
                    && matches!(self.level(root).1, Level::Items(_))
                {
                    return Some(Reaction::Close);
                }
                *self.current() = None;
                if let Hit::Item(i) = hit {
                    *self.current() = Some(i);
                    self.remembered = i;
                }
                None
            }
            Phase::Move => {
                let held = self.held?;
                let before = self.scroll;
                self.scroll_to(root, size, cell[1] - held.y);
                let hit = self.hit(root, size, cell);
                let is_same = self.current().is_some_and(|i| hit == Hit::Item(i));
                if self.scroll != before || !is_same {
                    *self.current() = None;
                }
                None
            }
            Phase::End => {
                let held = self.held.take();
                let hit = self.hit(root, size, cell);
                let selected = self.current().take();
                let held = held?;
                match (hit, selected) {
                    (Hit::Title, None) if held.on_title || self.style == Style::Game => {
                        let reaction = self.back();
                        *self.current() = None;
                        reaction
                    }
                    (Hit::Item(i), Some(selected)) if i == selected => {
                        let Level::Items(items) = self.level(root).1 else {
                            return None;
                        };
                        self.follow = true;
                        // The way to the new level goes through this item.
                        *self.current() = Some(i);
                        let reaction = self.activate(&items[i], None);
                        *self.current() = None;
                        reaction
                    }
                    _ => None,
                }
            }
            Phase::Cancel => {
                self.held = None;
                *self.current() = None;
                None
            }
        }
    }

    /// Row of the first item or line at the top, below the title if there is one.
    fn top(&self, title: Option<&str>, height: i32) -> i32 {
        height - self.style.margin() - if title.is_some() { TITLE_STEP } else { 0 }
    }

    fn hit(&self, root: &[Item], [width, height]: [i32; 2], [x, y]: [i32; 2]) -> Hit {
        let right = width - RIGHT;
        let covers = |label_x: i32, label_y: i32| {
            x >= label_x && (label_y..label_y + LABEL_HEIGHT).contains(&y)
        };
        let (title, level) = self.level(root);
        if let Some(title) = title {
            let title_x = right + 3 - self.title_width(title);
            if covers(title_x, height - self.style.margin()) {
                return Hit::Title;
            }
        }
        let Level::Items(items) = level else {
            return Hit::Nothing;
        };
        let top = self.top(title, height) + self.shown_scroll;
        let hit = items.iter().enumerate().position(|(i, item)| {
            let item_x = right - Font1::size(&item.label)[0];
            covers(item_x, top - i as i32 * ITEM_STEP)
        });
        hit.map_or(Hit::Nothing, Hit::Item)
    }

    /// The main menu shows an arrow before the title.
    fn title_width(&self, title: &str) -> i32 {
        let arrow = match self.style {
            Style::Main => Font1::size(icon::BACK.to_string())[0],
            Style::Game => 0,
        };
        arrow + Font1::size(title)[0]
    }

    fn max_scroll(&self, root: &[Item], height: i32) -> i32 {
        let (title, level) = self.level(root);
        let top = self.top(title, height);
        let below = match level {
            Level::Items(items) => (items.len() as i32 - 1) * ITEM_STEP,
            Level::Keys(keys) => keys.len() as i32 - GLYPH_HEIGHT,
            Level::Text(_) => 0,
        };
        (below - top).max(0)
    }

    fn scroll_to(&mut self, root: &[Item], size: [i32; 2], scroll: i32) {
        self.scroll = scroll.clamp(0, self.max_scroll(root, size[1]));
    }

    /// Draw it, except for a text to type.
    pub fn paint(&mut self, cells: &mut UiCells, font: &Font1, root: &[Item], dither: i32) {
        let (width, height) = (cells.width(), cells.height());
        let max_scroll = self.max_scroll(root, height);
        self.scroll = self.scroll.min(max_scroll);
        self.shown_scroll = self.shown_scroll.min(max_scroll);
        self.shown_scroll += (self.scroll - self.shown_scroll).signum();

        let style = |skin| FontStyle {
            skin,
            underline: false,
            dither,
        };
        let right = width - RIGHT;
        let (title, level) = self.level(root);
        if let Some(title) = title {
            let title_width = self.title_width(title);
            let [x, y] = [right + 3 - title_width, height - self.style.margin()];
            let pink = style(FontSkin::Pink);
            match self.style {
                Style::Main => {
                    font.paint(cells, x, y, format!("{}{title}", icon::BACK), pink);
                    font.underline(cells, x, y, title_width, pink);
                }
                Style::Game => font.paint(cells, x, y, title, pink),
            }
        }
        let top = self.top(title, height);
        // What is scrolled up goes behind the title.
        let ceiling = top + GLYPH_HEIGHT;
        let covered = cells.cells()[(ceiling.clamp(0, height) * width) as usize..].to_vec();
        let top = top + self.shown_scroll;
        match level {
            Level::Items(items) => {
                for (i, item) in items.iter().enumerate() {
                    let y = top - i as i32 * ITEM_STEP;
                    let is_selected = *self.selected.last().unwrap() == Some(i);
                    let skin = match is_selected {
                        true => FontSkin::Gold,
                        false => FontSkin::Grey,
                    };
                    let x = right - Font1::size(&item.label)[0];
                    font.paint(cells, x, y, &item.label, style(skin));
                    let icon = match item.kind {
                        ItemKind::Action(_) => None,
                        ItemKind::Switch(true, _) => Some(icon::ON),
                        ItemKind::Switch(false, _) => Some(icon::OFF),
                        _ => Some(icon::SUBMENU),
                    };
                    if let Some(icon) = icon {
                        font.paint(cells, right, y, icon.to_string(), style(FontSkin::Pink));
                    }
                    if is_selected && self.follow {
                        self.follow = false;
                        let y = y - self.shown_scroll + self.scroll;
                        self.scroll += (-y).max(0);
                        self.scroll -= (y + GLYPH_HEIGHT - ceiling).max(0);
                    }
                }
            }
            Level::Keys(keys) => paint_keys(cells, right + 3, top + GLYPH_HEIGHT - 1, keys),
            Level::Text(_) => {}
        }
        for (i, cell) in covered.into_iter().enumerate() {
            let [x, y] = [i as i32 % width, ceiling + i as i32 / width];
            if cells.get(x, y) != Some(cell) {
                *cells.cell_mut(x, y).unwrap() = cell;
            }
        }
    }
}

/// A list on black. The position is its upper right corner.
fn paint_keys(cells: &mut UiCells, right: i32, top: i32, keys: &[(&str, &str)]) {
    let left = right - KEYS_WIDTH;
    for (y, (key, meaning)) in (0..).map(|i| top - i).zip(keys) {
        for x in left..right {
            cells.put(x, y, b' ', color::BLACK, color::BLACK);
        }
        cells.label(left + 1, y, key, color::YELLOW, color::BLACK);
        cells.label(
            left + 1 + KEYS_COLUMN,
            y,
            meaning,
            color::WHITE,
            color::BLACK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [i32; 2] = [45, 36];

    fn items() -> Vec<Item> {
        let item = |label: &str, kind| Item {
            label: label.into(),
            kind,
        };
        vec![
            item("GO", ItemKind::Action(Command::NewGame)),
            item("KEYS", ItemKind::Keys(&[("a", "b"); 40])),
            item("NAME", ItemKind::Text(Field::Name)),
        ]
    }

    fn cells() -> UiCells {
        UiCells::from_cells(45, vec![Default::default(); 45 * 36])
    }

    #[test]
    fn a_list_of_keys_scrolls_and_can_be_left() {
        let (mut menu, root) = (Menu::new(Style::Main, true), items());
        let mut key = |key| {
            let reaction = menu.input(&root, SIZE, ScreenInput::Key(key));
            (0..40).for_each(|_| menu.paint(&mut cells(), &Font1::default(), &root, 0));
            (reaction, menu.scroll())
        };
        assert_eq!(key(ScreenKey::Down), (None, [0, 0]));
        assert_eq!(key(ScreenKey::Enter), (Some(Reaction::Changed), [0, 0]));
        assert_eq!(key(ScreenKey::Down), (None, [5, 5]));
        // The last of 40 lines is in the lowest row: 15 + 6 rows down, 4 up.
        assert_eq!(key(ScreenKey::PageDown), (None, [20, 20]));
        assert_eq!(key(ScreenKey::Left).0, Some(Reaction::Changed));
        assert_eq!(menu.selected(), [Some(1)]);
    }

    #[test]
    fn scrolled_entries_go_behind_the_title() {
        let (mut menu, root) = (Menu::new(Style::Main, true), items());
        menu.input(&root, SIZE, ScreenInput::Key(ScreenKey::Down));
        menu.input(&root, SIZE, ScreenInput::Key(ScreenKey::Enter));
        let mut first = cells();
        menu.paint(&mut first, &Font1::default(), &root, 0);
        menu.input(&root, SIZE, ScreenInput::Wheel(-1));
        let mut scrolled = cells();
        (0..5).for_each(|_| {
            scrolled = cells();
            menu.paint(&mut scrolled, &Font1::default(), &root, 0);
        });
        let above_list = 45 * (36 - 15 - 6 + 5);
        assert_eq!(first.cells()[above_list..], scrolled.cells()[above_list..]);
    }

    #[test]
    fn a_touch_beside_the_menu_closes_only_the_one_in_the_game() {
        let root = items();
        let touch = ScreenInput::Pointer {
            id: 1,
            phase: Phase::Begin,
            cell: [2, 2],
        };
        let mut menu = Menu::new(Style::Main, true);
        assert_eq!(menu.input(&root, SIZE, touch), None);
        let mut menu = Menu::new(Style::Game, true);
        assert_eq!(menu.input(&root, SIZE, touch), Some(Reaction::Close));
    }
}
