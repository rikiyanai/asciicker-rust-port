//! The interface, drawn on palette cells over the finished world.
//!
//! The render pipeline leaves its cells in [`UiCells`]. Then the systems in [`UiSet`]
//! draw on them in the order of C++ `Game::Render`; later ones cover earlier ones.

pub mod background;
pub mod bars;
pub mod cells;
pub mod data;
pub mod font;
pub mod gamepad_map;
pub mod hud;
pub mod inventory;
pub mod keyboard;
pub mod labels;
pub mod lexer;
pub mod menu;
pub mod minimap;
pub mod pickup;
pub mod ski;
pub mod sprites;
pub mod state;
pub mod talk;
pub mod talkbox;
pub mod touch;

use bevy::prelude::*;

pub use cells::{Blit, Clip, Rect, UiCells, color};
pub use font::{Font1, FontSkin, FontStyle, icon};
pub use sprites::UiSprites;
pub use state::UiState;

use crate::game::state::GameState;
use crate::output::ascii_cell_grid::AsciiCellGrid;
use crate::render::glide::Layers;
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
        app.add_plugins((
            hud::HudPlugin,
            labels::LabelsPlugin,
            minimap::MinimapPlugin,
            inventory::InventoryPlugin,
            pickup::PickupPlugin,
            menu::MenuPlugin,
            talk::TalkPlugin,
            touch::TouchPlugin,
            ski::SkiPlugin,
        ));
        app.add_systems(
            Update,
            (state::update_slide_steps, state::slide_scene).chain(),
        );
        app.add_systems(PostUpdate, (begin.in_set(Begin), present.in_set(Present)));
    }
}

fn begin(mut cells: ResMut<UiCells>, grid: Res<AsciiCellGrid>) {
    cells.begin(&grid);
}

fn present(
    mut cells: ResMut<UiCells>,
    mut grid: ResMut<AsciiCellGrid>,
    layers: Option<ResMut<Layers>>,
) {
    if let Some(mut layers) = layers.filter(|layers| layers.is_on) {
        if !cells.has_world() {
            // Nothing drew the world, so nothing of it can move.
            layers.begin(grid.cells_count());
        }
        if layers.cells.len() == grid.cells_count() {
            cells.mark(&mut layers.cells);
        }
    }
    cells.present(&mut grid);
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::data::*;
    use super::*;
    use crate::game::WaterLevel;
    use crate::render::WaterConfig;
    use crate::render::assembly::MeshRegistry;
    use crate::render::camera::GameCamera;
    use crate::render::sprite_atlas::SpriteRegistry;
    use crate::terrain::RuntimeTerrain;
    use crate::world::RuntimeWorld;

    pub const WIDTH: usize = 106;
    const HEIGHT: usize = 76;

    /// The interface in a game without a world.
    fn game() -> App {
        app(GameState::Playing)
    }

    pub fn app(state: GameState) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(state)
            .insert_resource(AsciiCellGrid::new(WIDTH as u32, HEIGHT as u32))
            .insert_resource(WaterLevel(0.0))
            .insert_resource(WaterConfig {
                water_z: 0.0,
                ripple_time: 0.0,
            })
            .init_resource::<GameCamera>()
            .init_resource::<SpriteRegistry>()
            .init_resource::<MeshRegistry>()
            .init_resource::<RuntimeTerrain>()
            .init_resource::<RuntimeWorld>()
            .add_plugins(UiPlugin);
        app
    }

    /// The glyphs on the screen, row by row from the bottom.
    fn screen(app: &App) -> Vec<String> {
        let glyphs = &app.world().resource::<AsciiCellGrid>().char_indices;
        let row = |row: &[u16]| row.iter().map(|&gl| gl as u8 as char).collect();
        glyphs.chunks(WIDTH).map(row).collect()
    }

    #[test]
    fn later_sets_draw_over_earlier_ones() {
        let mut app = game();
        for (set, text) in [
            (UiSet::Reconnecting, "r"),
            (UiSet::Menu, "mm"),
            (UiSet::Status, "sss"),
        ] {
            let draw = move |mut cells: ResMut<UiCells>| {
                cells.label(0, 40, text, color::WHITE, color::BLACK);
            };
            app.add_systems(PostUpdate, draw.in_set(set));
        }
        app.update();
        assert_eq!(screen(&app)[40][..4], *"rms ");
    }

    #[test]
    fn widgets_show_the_state_of_the_game() {
        let mut app = game();
        app.update();
        let top = &screen(&app)[HEIGHT - 1];
        assert!(top.contains("OFF LINE") && !top.contains("PING"), "{top}");

        app.insert_resource(ConnectionState {
            is_online: true,
            lag_ms: 42,
            ..default()
        });
        app.insert_resource(OwnedItems(vec![OwnedItem {
            id: 7,
            label: "normal_sword".into(),
            is_equipped: false,
            is_mount: false,
            sprite: String::new(),
        }]));
        app.update();
        let rows = screen(&app);
        assert!(rows[HEIGHT - 1].contains("PING:42ms"));
        assert!(rows[1].contains("AUTH ITEMS 1  normal_sword"));

        app.world_mut().resource_mut::<UiState>().show_inventory = true;
        for _ in 0..UiState::INVENTORY_WIDTH {
            app.update();
        }
        assert!(
            screen(&app)
                .iter()
                .any(|row| row.contains("AUTH INVENTORY 1"))
        );

        let mut ui = app.world_mut().resource_mut::<UiState>();
        ui.show_inventory = false;
        ui.show_player_list = true;
        ui.show_camera_text = true;
        app.update();
        let rows = screen(&app);
        assert!(rows[1].contains("Players (1/0)") && rows[4].contains("CAM pos"));
    }
}
