//! Text at places in the world: names of players and the numbers of hits.

use std::time::Duration;

use bevy::prelude::*;

use super::cells::{UiCells, color};
use super::data::{ActorKind, DamageNumbers, LocalVitals, RemoteActors};
use super::{UiSet, data::ConnectionState};
use crate::render::camera::GameCamera;
use crate::render::sprite_atlas::SpriteRegistry;

const DAMAGE_LIFETIME: Duration = Duration::from_secs(1);

pub(super) struct LabelsPlugin;

impl Plugin for LabelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                draw_names.in_set(UiSet::Names),
                draw_damage.in_set(UiSet::Damage),
            ),
        );
    }
}

/// Write a name below somebody at cell `[x, y]`. `anchor` is the height of the anchor of
/// their sprite in half cells.
pub fn name(cells: &mut UiCells, [x, y]: [i32; 2], anchor: i32, name: &[u8], is_local: bool) {
    let (prefix, fg) = if is_local {
        (b"YOU:", color::LT_GREEN)
    } else {
        (b"NET:", color::LT_CYAN)
    };
    let label = [prefix, name].concat();
    let left = x - label.len() as i32 / 2;
    cells.label(left, y - anchor / 2 - 1, label, fg, color::BLACK);
}

/// Height above the place of a hit at which its number is after `age`.
pub fn damage_rise(age: Duration) -> f32 {
    2.0 * age.as_micros() as f32 / DAMAGE_LIFETIME.as_micros() as f32
}

/// Write the number of a hit centered at a cell.
pub fn damage(cells: &mut UiCells, [x, y]: [i32; 2], amount: i32, age: Duration) {
    let text = format!("-{amount}");
    let fg = if age < DAMAGE_LIFETIME * 7 / 10 {
        color::LT_RED
    } else {
        color::DK_RED
    };
    cells.label(x - text.len() as i32 / 2, y, text, fg, color::BLACK);
}

fn draw_names(
    mut cells: ResMut<UiCells>,
    camera: Res<GameCamera>,
    connection: Res<ConnectionState>,
    local: Res<LocalVitals>,
    remotes: Res<RemoteActors>,
    sprites: Res<SpriteRegistry>,
) {
    if !connection.is_online {
        return;
    }
    let anchor = |sprite: &str| sprites.loaded.get(sprite).map_or(0, |s| s.anchors[0][1]);
    let players = remotes.0.iter().filter(|a| a.kind == ActorKind::Player);
    for actor in players {
        if let Some((cell, moved)) = camera.place(actor.pos) {
            let anchor = anchor(&actor.sprite);
            cells.moved(moved, |cells| {
                name(cells, cell, anchor, &actor.name, false);
            });
        }
    }
    if let Some((cell, moved)) = camera.place(local.pos) {
        let anchor = anchor(&local.sprite);
        cells.moved(moved, |cells| {
            name(cells, cell, anchor, &local.name, true);
        });
    }
}

fn draw_damage(
    mut cells: ResMut<UiCells>,
    camera: Res<GameCamera>,
    time: Res<Time>,
    mut numbers: ResMut<DamageNumbers>,
) {
    let now = time.elapsed();
    if numbers.0.is_empty() {
        return;
    }
    numbers.0.retain(|n| now - n.dealt_at < DAMAGE_LIFETIME);
    for number in &numbers.0 {
        let age = now - number.dealt_at;
        let [x, y, z] = number.pos;
        if let Some((cell, moved)) = camera.place([x, y, z + damage_rise(age)]) {
            cells.moved(moved, |cells| damage(cells, cell, number.amount, age));
        }
    }
}
