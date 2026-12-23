//! The states of the game, its water level and the weather.

pub mod state;
pub mod weather;

use bevy::prelude::*;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::maps::CurrentMap;
use crate::render::WaterConfig;
use crate::system_sets::{CharacterSet, RenderSet};
use crate::ui::UiSet;

use state::GameState;

/// Height of the water in world units.
#[derive(Resource)]
pub struct WaterLevel(pub f32);

impl Default for WaterLevel {
    fn default() -> Self {
        Self(55.0 / HEIGHT_SCALE as f32)
    }
}

fn take_water_level(map: Res<CurrentMap>, mut water: ResMut<WaterLevel>) {
    water.0 = map.water / HEIGHT_SCALE as f32;
}

/// Pictures count in raw heights.
fn show_water_level(water: Res<WaterLevel>, mut config: ResMut<WaterConfig>) {
    config.water_z = water.0 * HEIGHT_SCALE as f32;
}

pub struct GamePlugin;

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.init_state::<GameState>()
            .init_resource::<WaterLevel>()
            .init_resource::<weather::Weather>();

        let playing = in_state(GameState::Playing);
        app.configure_sets(
            PostUpdate,
            RenderSet::Pipeline
                .after(CharacterSet::SpritePush)
                .run_if(playing.clone()),
        );
        app.configure_sets(Update, RenderSet::WaterTime.run_if(playing.clone()));
        app.add_systems(
            Update,
            (
                take_water_level.run_if(resource_exists_and_changed::<CurrentMap>),
                (
                    show_water_level,
                    weather::change_weather,
                    weather::update_weather,
                )
                    .chain()
                    .run_if(playing.clone()),
            )
                .chain(),
        );
        app.add_systems(
            PostUpdate,
            weather::draw_weather
                .in_set(UiSet::Weather)
                .run_if(playing),
        );
    }
}
