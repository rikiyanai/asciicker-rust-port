//! Main menu: title screen, item navigation, and menu rendering.
//!
//! Maps to C++ mainmenu.cpp: MainMenu struct, Paint/Scale.

use bevy::prelude::*;

use crate::game::state::GameState;
use crate::ui::{Font1, FontSkin, UiCells};

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Action performed when a menu item is activated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Start a new game: transitions to Loading state.
    StartGame,
    /// Exit the application.
    Quit,
}

/// A single menu item with a display label and associated action.
#[derive(Clone, Debug)]
pub struct MenuItem {
    /// Text label displayed in the menu.
    pub label: String,
    /// Action performed when this item is activated.
    pub action: MenuAction,
}

/// Main menu resource: items list and current selection.
///
/// Default: two items ("Start Game", "Quit"), selected_index = 0.
#[derive(Resource, Debug)]
pub struct MainMenu {
    /// Ordered list of menu items.
    pub items: Vec<MenuItem>,
    /// Index of the currently selected item.
    pub selected_index: usize,
}

impl Default for MainMenu {
    fn default() -> Self {
        Self {
            items: vec![
                MenuItem {
                    label: "Start Game".to_string(),
                    action: MenuAction::StartGame,
                },
                MenuItem {
                    label: "Quit".to_string(),
                    action: MenuAction::Quit,
                },
            ],
            selected_index: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// Navigate menu items with Up/Down arrows. Wraps around.
pub fn menu_navigation(keys: Res<ButtonInput<KeyCode>>, mut menu: ResMut<MainMenu>) {
    let count = menu.items.len();
    if count == 0 {
        return;
    }

    if keys.just_pressed(KeyCode::ArrowUp) {
        menu.selected_index = if menu.selected_index == 0 {
            count - 1
        } else {
            menu.selected_index - 1
        };
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        menu.selected_index = (menu.selected_index + 1) % count;
    }
}

/// Activate selected menu item on Enter key.
///
/// P7-103 FIX: AppExit uses MessageWriter<AppExit> in Bevy 0.18
/// (EventWriter<AppExit> was removed).
pub fn menu_activate(
    keys: Res<ButtonInput<KeyCode>>,
    menu: Res<MainMenu>,
    mut next_state: ResMut<NextState<GameState>>,
    mut app_exit: MessageWriter<AppExit>,
) {
    if !keys.just_pressed(KeyCode::Enter) {
        return;
    }

    if let Some(item) = menu.items.get(menu.selected_index) {
        match item.action {
            MenuAction::StartGame => {
                next_state.set(GameState::Loading);
                info!("Menu: Start Game -> Loading");
            }
            MenuAction::Quit => {
                // AppExit requires MessageWriter<AppExit> in Bevy 0.18 -- NOT EventWriter<AppExit>.
                app_exit.write(AppExit::Success);
                info!("Menu: Quit -> AppExit");
            }
        }
    }
}

/// Draw the title and below it the items, the selected one in gold.
pub fn render_menu(mut cells: ResMut<UiCells>, menu: Res<MainMenu>, font: Res<Font1>) {
    let mut y = cells.height() * 2 / 3;
    let mut paint = |text: &str, y, skin| {
        let x = (cells.width() - Font1::size(text)[0]) / 2;
        font.paint(&mut cells, x, y, text, skin);
    };
    paint("ASCIICKER", y, FontSkin::Pink);
    y -= 3;
    for (i, item) in menu.items.iter().enumerate() {
        y -= 6;
        let skin = if i == menu.selected_index {
            FontSkin::Gold
        } else {
            FontSkin::Grey
        };
        paint(&item.label.to_uppercase(), y, skin);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_main_menu_default() {
        let menu = MainMenu::default();
        assert_eq!(menu.items.len(), 2);
        assert_eq!(menu.selected_index, 0);
        assert_eq!(menu.items[0].label, "Start Game");
        assert_eq!(menu.items[0].action, MenuAction::StartGame);
        assert_eq!(menu.items[1].label, "Quit");
        assert_eq!(menu.items[1].action, MenuAction::Quit);
    }

    #[test]
    fn test_navigation_wraps_down() {
        let mut menu = MainMenu::default();
        assert_eq!(menu.selected_index, 0);

        // Move down past last item -> wraps to 0
        menu.selected_index = (menu.selected_index + 1) % menu.items.len();
        assert_eq!(menu.selected_index, 1);
        menu.selected_index = (menu.selected_index + 1) % menu.items.len();
        assert_eq!(menu.selected_index, 0); // wrapped
    }

    #[test]
    fn test_navigation_wraps_up() {
        let mut menu = MainMenu::default();
        assert_eq!(menu.selected_index, 0);

        // Move up from 0 -> wraps to last
        let count = menu.items.len();
        menu.selected_index = if menu.selected_index == 0 {
            count - 1
        } else {
            menu.selected_index - 1
        };
        assert_eq!(menu.selected_index, 1); // wrapped to last
    }
}
