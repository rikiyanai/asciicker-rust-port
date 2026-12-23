//! Queues the sprites of the characters for the renderer.

use bevy::prelude::*;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::physics::PhysicsIO;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};

use super::animation::AnimationState;
use super::equipment::{Armor, Helmet, Mount, Shield, SpriteReq, Weapon};
use super::state_machine::{ActionState, Character};

/// Queue the sprite of every character. Runs in PostUpdate, after physics.
pub fn query_character_sprites(
    characters: Query<(&SpriteReq, &ActionState, &AnimationState, &Transform), With<Character>>,
    physics_io: Res<PhysicsIO>,
    mut sprite_queue: ResMut<SpriteQueue>,
) {
    for (sprite_req, action, anim_state, transform) in &characters {
        let req = SpriteReq {
            action: *action,
            ..sprite_req.clone()
        };
        let Some(sprite_name) = req.sprite_name() else {
            continue;
        };
        let [x, y, z] = transform.translation.to_array();
        let is_walking = *action == ActionState::None && physics_io.player_stp >= 0;
        sprite_queue.push(SpriteRenderEntry {
            sprite_name,
            // Physics heights are in world units, sprites want raw ones.
            pos: [x, y, z * HEIGHT_SCALE as f32],
            yaw: physics_io.player_dir,
            anim: is_walking as usize,
            frame: anim_state.frame_index as usize,
            is_character: true,
        });
    }
}

/// Load every sprite a character can have, so that none is missing for a moment when
/// the equipment or the action changes.
pub fn load_character_sprites(
    registry: Option<ResMut<SpriteRegistry>>,
    asset_server: Option<Res<AssetServer>>,
) {
    let (Some(mut registry), Some(asset_server)) = (registry, asset_server) else {
        return;
    };
    for req in all_sprite_reqs() {
        if let Some(name) = req.sprite_name() {
            registry.request(&name, &asset_server);
        }
    }
}

/// Every combination of equipment, mount and the actions that differ in sprite.
fn all_sprite_reqs() -> impl Iterator<Item = SpriteReq> {
    let actions = [ActionState::None, ActionState::Attack, ActionState::Fall];
    let mounts = [Mount::None, Mount::Wolf, Mount::Bee];
    let weapons = [Weapon::None, Weapon::RegularSword, Weapon::RegularCrossbow];
    let count = actions.len() * mounts.len() * weapons.len() * 8;
    (0..count).map(move |i| SpriteReq {
        armor: [Armor::None, Armor::RegularArmor][i % 2],
        helmet: [Helmet::None, Helmet::RegularHelmet][i / 2 % 2],
        shield: [Shield::None, Shield::RegularShield][i / 4 % 2],
        weapon: weapons[i / 8 % 3],
        mount: mounts[i / 24 % 3],
        action: actions[i / 72],
        ..SpriteReq::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_characters_are_queued() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(PhysicsIO {
                player_dir: 90.0,
                player_stp: 2048,
                ..Default::default()
            })
            .init_resource::<SpriteQueue>()
            .add_systems(Update, query_character_sprites);
        app.world_mut()
            .spawn((Character, Transform::from_xyz(5.0, 6.0, 7.0)));
        app.world_mut().spawn((
            SpriteReq::default(),
            ActionState::None,
            AnimationState::default(),
            Transform::default(),
        ));
        app.update();

        let mut queue = app.world_mut().resource_mut::<SpriteQueue>();
        let entries: Vec<_> = queue.drain().collect();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.sprite_name, "player-0000");
        assert_eq!(entry.pos, [5.0, 6.0, 7.0 * 16.0]);
        assert_eq!((entry.yaw, entry.anim), (90.0, 1), "walking east");
    }

    #[test]
    fn every_character_sprite_has_a_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sprites");
        let names: std::collections::BTreeSet<_> = all_sprite_reqs()
            .filter_map(|req| req.sprite_name())
            .collect();
        assert_eq!(names.len(), 112);
        for name in names {
            assert!(dir.join(format!("{name}.xp")).exists(), "{name}");
        }
    }
}
