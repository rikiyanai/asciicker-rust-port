//! The head-up display: status line, bars with the corner buttons, ping, player list and
//! camera text.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;

use super::bars;
use super::cells::{Blit, UiCells, color::*};
use super::data::{ActorKind, ConnectionState, LocalVitals, RemoteActors};
use super::{UiSet, UiSprites, UiState};
use crate::game::WaterLevel;
use crate::render::camera::GameCamera;
use crate::system_sets::debug_keys_enabled;

pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, toggle_camera_text.run_if(debug_keys_enabled));
        app.init_resource::<FrameRate>().add_systems(
            PostUpdate,
            (
                draw_status.in_set(UiSet::Status),
                (draw_bars, move_buttons).chain().in_set(UiSet::Bars),
                draw_ping
                    .in_set(UiSet::Ping)
                    .run_if(|connection: Res<ConnectionState>| connection.is_online),
                draw_player_list.in_set(UiSet::PlayerList).run_if(
                    |connection: Res<ConnectionState>, ui: Res<UiState>| {
                        connection.is_online && ui.show_player_list
                    },
                ),
                draw_camera_text
                    .in_set(UiSet::CameraText)
                    .run_if(|ui: Res<UiState>| {
                        ui.show_camera_text && !ui.clean_view && !ui.is_menu_open
                    }),
            ),
        );
    }
}

/// When the last frames were drawn.
#[derive(Resource, Default)]
struct FrameRate(VecDeque<Duration>);

impl FrameRate {
    const FRAMES: usize = 100;

    /// Count a frame. Returns ten times the average number of frames per second.
    fn tick(&mut self, now: Duration) -> u32 {
        self.0.push_back(now);
        if self.0.len() > Self::FRAMES + 1 {
            self.0.pop_front();
        }
        let us = (now - self.0[0]).as_micros().max(1);
        (((self.0.len() as u128 - 1) * 10_000_000 + us / 2) / us) as u32
    }
}

/// The top row.
pub fn status(cells: &mut UiCells, connection: &ConnectionState, fps_x10: u32) {
    let fps = format!("{}.{} fps", fps_x10 / 10, fps_x10 % 10);
    let (text, fg, bk) = if connection.is_online {
        (
            format!("ON LINE {:4} | {fps}", connection.lag_ms),
            BLACK,
            DK_GREEN,
        )
    } else {
        (format!("OFF LINE | {fps}"), YELLOW, DK_RED)
    };
    let (width, top) = (cells.width(), cells.height() - 1);
    for x in 0..width {
        cells.put(x, top, b' ', fg, bk);
    }
    cells.label(width / 2 - text.len() as i32 / 2, top, text, fg, bk);
}

pub fn ping(cells: &mut UiCells, lag_ms: u32) {
    let (fg, bk) = match lag_ms {
        0..100 => (WHITE, DK_GREEN),
        100..200 => (BLACK, YELLOW),
        _ => (WHITE, DK_RED),
    };
    let text = format!("PING:{lag_ms}ms");
    let x = (cells.width() - text.len() as i32 - 1).max(0);
    cells.label(x, cells.height() - 1, text, fg, bk);
}

pub fn player_list(
    cells: &mut UiCells,
    connection: &ConnectionState,
    local: &LocalVitals,
    remotes: &RemoteActors,
) {
    const WIDTH: usize = 22;
    let left = (cells.width() - WIDTH as i32 - 1).max(0);
    let mut y = 1;
    let mut row = |mut text: Vec<u8>, fg, bk| {
        text.resize(WIDTH, b' ');
        cells.label(left, y, text, fg, bk);
        y += 1;
    };
    let player = |name: &[u8], lag_ms: Option<u32>| {
        let mut text = [b" ", name].concat();
        text.resize(text.len().max(17), b' ');
        let lag = lag_ms.map_or("-".to_string(), |lag| lag.to_string());
        text.extend(format!(" {lag:>3}").bytes());
        text
    };
    let players = || remotes.0.iter().filter(|a| a.kind == ActorKind::Player);
    let title = format!(
        " Players ({}/{}) ",
        players().count() + 1,
        connection.max_players
    );
    row(title.into(), WHITE, DK_BLUE);
    row(
        player(&local.name, Some(connection.lag_ms)),
        LT_GREEN,
        DK_GREY,
    );
    for actor in players() {
        let fg = if actor.is_alive { LT_CYAN } else { DK_RED };
        row(player(&actor.name, actor.lag_ms), fg, DK_GREY);
    }
}

/// The bars, the text between them and the buttons in the upper corners, which are out
/// of the picture when `bars_pos` is 0.
pub fn bars(
    cells: &mut UiCells,
    sprites: &UiSprites,
    bars_pos: i32,
    local: &LocalVitals,
    zoom: f32,
) {
    const MIN_TEXT: i32 = 28;
    let (width, y) = (cells.width(), cells.height() - bars::HEIGHT);
    let text_width = |bar: i32| width - 2 * bars_pos - 2 * bar - 2;
    let mut bar = (width - 14) / 3;
    if text_width(bar) < MIN_TEXT {
        bar = (bar - (MIN_TEXT - text_width(bar) + 1) / 2).max(12);
    }

    let max_hp = if local.max_hp > 0 { local.max_hp } else { 100 };
    let share = local.hp.clamp(0, max_hp) as f32 / max_hp as f32;
    bars::paint(cells, bars_pos, y, bar, share, false);
    bars::paint(cells, width - bars_pos - bar, y, bar, 1.0, true);

    let text_width = text_width(bar);
    if text_width >= 16 {
        let [px, py, pz] = local.pos;
        let place = format!("x{px:.1} y{py:.1} z{pz:.1}");
        let view = format!("yaw {:.1} dir {:.1} zm {zoom:.2}", local.yaw, local.dir);
        let x = bars_pos + bar + 1;
        cells.mini_text(x, y + 1, place, WHITE, BLACK, text_width);
        cells.mini_text(x, y + 2, view, WHITE, BLACK, text_width);
    }

    let [button_w, button_h] = sprites.buttons.frame_size.map(|v| v as i32);
    let (hidden, y) = (UiState::BUTTONS_SHOWN - bars_pos, cells.height() - button_h);
    cells.blit(&sprites.buttons, 0, -hidden, y, Blit::default());
    cells.blit(
        &sprites.buttons,
        1,
        hidden + width - button_w,
        y,
        Blit::default(),
    );
}

fn draw_status(
    mut cells: ResMut<UiCells>,
    connection: Res<ConnectionState>,
    time: Res<Time>,
    mut frame_rate: ResMut<FrameRate>,
) {
    status(&mut cells, &connection, frame_rate.tick(time.elapsed()));
}

fn draw_ping(mut cells: ResMut<UiCells>, connection: Res<ConnectionState>) {
    ping(&mut cells, connection.lag_ms);
}

fn draw_player_list(
    mut cells: ResMut<UiCells>,
    connection: Res<ConnectionState>,
    local: Res<LocalVitals>,
    remotes: Res<RemoteActors>,
) {
    player_list(&mut cells, &connection, &local, &remotes);
}

fn draw_bars(
    mut cells: ResMut<UiCells>,
    ui: Res<UiState>,
    sprites: Res<UiSprites>,
    local: Res<LocalVitals>,
    camera: Res<GameCamera>,
) {
    if !ui.clean_view {
        bars(&mut cells, &sprites, ui.bars_pos, &local, camera.zoom);
    }
}

fn move_buttons(mut ui: ResMut<UiState>) {
    let step = if ui.show_buttons { 1 } else { -1 };
    ui.bars_pos = (ui.bars_pos + step).clamp(0, UiState::BUTTONS_SHOWN);
}

/// Ctrl+Alt+C. In C++ it is F9, which the Classic runtime uses for the clean view.
fn toggle_camera_text(keys: Res<ButtonInput<KeyCode>>, mut ui: ResMut<UiState>) {
    if keys.just_pressed(KeyCode::KeyC) {
        ui.show_camera_text = !ui.show_camera_text;
    }
}

fn draw_camera_text(
    mut cells: ResMut<UiCells>,
    camera: Res<GameCamera>,
    local: Res<LocalVitals>,
    water: Res<WaterLevel>,
) {
    let [x, y, z] = local.pos;
    let [lx, ly, lz] = Vec3::from(camera.light_dir).normalize_or_zero().to_array();
    let water = water.0 * crate::asset_loader::constants::HEIGHT_SCALE as f32;
    let lines = [
        format!("water {water:.0}"),
        format!(
            "light {lx:.2} {ly:.2} {lz:.2} amb {:.2}",
            camera.light_ambient
        ),
        format!("yaw {:.2} zoom {:.2}", local.yaw, camera.zoom),
        format!("CAM pos {x:.2} {y:.2} {z:.2}"),
    ];
    for (y, line) in (1..).zip(lines) {
        cells.label(1, y, line, WHITE, BLACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rate_is_the_average_of_the_last_frames() {
        let mut rate = FrameRate::default();
        assert_eq!(rate.tick(Duration::ZERO), 0);
        for i in 1..=100 {
            rate.tick(Duration::from_millis(100 * i));
        }
        assert_eq!(rate.tick(Duration::from_millis(10_100)), 100);
        let last = (1..=100).map(|i| rate.tick(Duration::from_millis(10_100 + 8 * i)));
        assert_eq!(last.last(), Some(1250));
    }
}
