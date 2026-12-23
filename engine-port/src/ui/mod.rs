//! The interface, drawn on palette cells over the finished world.
//!
//! The render pipeline leaves its cells in [`UiCells`]. Then the systems in [`UiSet`]
//! draw on them in the order of C++ `Game::Render`; later ones cover earlier ones.

pub mod background;
pub mod cells;
pub mod data;
pub mod font;
pub mod gamepad_map;
pub mod keyboard;
pub mod lexer;
pub mod menu;
pub mod sprites;
pub mod state;
pub mod talk;
pub mod talkbox;

use bevy::prelude::*;

pub use cells::{Blit, Clip, Rect, UiCells, color};
pub use font::{Font1, FontSkin, FontStyle, icon};
pub use sprites::UiSprites;
pub use state::UiState;

use crate::game::state::GameState;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::system_sets::RenderSet;

/// Steps of drawing the interface, in `PostUpdate` after [`RenderSet::Pipeline`]. All
/// except `Begin`, `Keyboard`, `GamepadScreen`, `Menu`, `Reconnecting` and `Present`
/// run only while the game is played.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiSet {
    /// Takes over the world or starts a black frame.
    Begin,
    /// Health bars over the heads.
    HealthBars,
    Weather,
    Minimap,
    Script,
    Status,
    Speech,
    Names,
    Damage,
    InventoryFrame,
    PickupStrip,
    InventoryList,
    /// Health and mana with the text and the buttons beside them.
    Bars,
    TalkBox,
    ItemHint,
    Keyboard,
    Ping,
    PlayerList,
    GamepadScreen,
    Menu,
    CameraText,
    Screenshot,
    Reconnecting,
    /// Copies the changed cells to the output.
    Present,
}

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiCells>()
            .init_resource::<UiState>()
            .init_resource::<Font1>()
            .init_resource::<UiSprites>()
            .init_resource::<data::LocalVitals>()
            .init_resource::<data::RemoteActors>()
            .init_resource::<data::OwnedItems>()
            .init_resource::<data::PickupItems>()
            .init_resource::<data::SpeechFeed>()
            .init_resource::<data::DamageNumbers>()
            .init_resource::<data::ConnectionState>()
            .init_resource::<data::MapMarkers>();

        use UiSet::*;
        let playing = in_state(GameState::Playing);
        app.configure_sets(
            PostUpdate,
            (
                Begin,
                (
                    HealthBars, Weather, Minimap, Script, Status, Speech, Names, Damage,
                )
                    .chain()
                    .run_if(playing.clone()),
                (
                    InventoryFrame,
                    PickupStrip,
                    InventoryList,
                    Bars,
                    TalkBox,
                    ItemHint,
                )
                    .chain()
                    .run_if(playing.clone()),
                Keyboard,
                (Ping, PlayerList).chain().run_if(playing.clone()),
                (GamepadScreen, Menu).chain(),
                (CameraText, Screenshot).chain().run_if(playing),
                Reconnecting,
                Present,
            )
                .chain()
                .after(RenderSet::Pipeline),
        );
        app.add_plugins((menu::MenuPlugin, talk::TalkPlugin));
        app.add_systems(Update, state::update_slide_steps);
        app.add_systems(PostUpdate, (begin.in_set(Begin), present.in_set(Present)));
    }
}

fn begin(mut cells: ResMut<UiCells>, grid: Res<AsciiCellGrid>) {
    cells.begin(&grid);
}

fn present(mut cells: ResMut<UiCells>, mut grid: ResMut<AsciiCellGrid>) {
    cells.present(&mut grid);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;

    #[test]
    fn later_sets_draw_over_earlier_ones() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameState::Playing)
            .insert_resource(AsciiCellGrid::new(4, 1))
            .add_plugins(UiPlugin);
        for (set, text) in [
            (UiSet::Reconnecting, "r"),
            (UiSet::Menu, "mm"),
            (UiSet::Status, "sss"),
        ] {
            let draw = move |mut cells: ResMut<UiCells>| {
                cells.label(0, 0, text, color::WHITE, color::BLACK);
            };
            app.add_systems(PostUpdate, draw.in_set(set));
        }
        app.update();
        let glyphs = &app.world().resource::<AsciiCellGrid>().char_indices;
        assert_eq!(glyphs[..], (*b"rms ").map(u16::from));
    }
}
