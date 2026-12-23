//! Shows the one local character as an [`Actor`], as long as no server decides how actors
//! look.

use asciicker_sim::appearance::{Appearance, Combat, ENTRY_EQUIPPED, Entry, Life, Locomotion};
use asciicker_sim::catalog::{self, item_id, mount_id, slot};
use bevy::prelude::*;

use super::equipment::{Armor, Helmet, Mount, Shield, SpriteReq, Weapon};
use super::state_machine::{ActionState, Character};
use crate::actors::{Actor, GameTick, Sample};
use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::physics::PhysicsIO;
use crate::render::camera::GameCamera;

const TICKS_PER_SECOND: f64 = 30.0;

pub fn sync_actor(
    mut characters: Query<(&SpriteReq, &ActionState, &mut Actor), With<Character>>,
    physics_io: Res<PhysicsIO>,
    time: Res<Time>,
    mut tick: ResMut<GameTick>,
    mut camera: ResMut<GameCamera>,
) {
    camera.yaw = physics_io.yaw;
    // Starts at 1: 0 means that something has not happened.
    tick.0 = 1 + (time.elapsed_secs_f64() * TICKS_PER_SECOND) as u32;
    let [x, y, z] = physics_io.pos;
    for (equipment, action, mut actor) in &mut characters {
        actor.pos = [x, y, z * HEIGHT_SCALE as f32];
        actor.sample = Sample {
            pos: actor.pos,
            tick: tick.0,
        };
        actor.yaw = physics_io.player_dir;
        actor.is_player = true;
        actor.appearance = appearance(equipment);
        actor.life = match action {
            ActionState::Fall | ActionState::Dead => Life::Dead,
            _ => Life::Alive,
        };
        let combat = match action {
            ActionState::Attack => Combat::Attacking,
            _ => Combat::None,
        };
        let Actor {
            appearance,
            presentation,
            life,
            ..
        } = &mut *actor;
        presentation.update(appearance, *life, combat, tick.0);
        presentation.locomotion = if physics_io.player_stp >= 0 {
            Locomotion::Moving
        } else {
            Locomotion::Idle
        };
    }
}

fn appearance(equipment: &SpriteReq) -> Appearance {
    let mut appearance = Appearance::default();
    appearance.apply_profile(&catalog::PROFILES[0]);
    appearance.set_mount(match equipment.mount {
        Mount::None => 0,
        Mount::Wolf => mount_id::WOLF,
        Mount::Bee => mount_id::BEE,
    });
    let gear = [
        (
            slot::ARMOR,
            (equipment.armor == Armor::RegularArmor).then_some(item_id::ARMOUR),
        ),
        (
            slot::HEAD,
            (equipment.helmet == Helmet::RegularHelmet).then_some(item_id::HELMET),
        ),
        (
            slot::SHIELD,
            (equipment.shield == Shield::RegularShield).then_some(item_id::SHIELD),
        ),
        (
            slot::WEAPON,
            match equipment.weapon {
                Weapon::None => None,
                Weapon::RegularSword => Some(item_id::SWORD),
                Weapon::RegularCrossbow => Some(item_id::CROSSBOW),
            },
        ),
    ];
    for (slot, item) in gear {
        if let Some(item) = item {
            appearance.wear(Entry {
                slot,
                item,
                style: catalog::STYLE_DEFAULT,
                flags: ENTRY_EQUIPPED,
                instance: 0,
            });
        }
    }
    appearance
}
