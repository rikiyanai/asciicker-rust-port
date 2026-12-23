//! Lets the player walk without a server: hands the intent to the physics of this
//! crate. To be removed with `physics` when the server moves the player.

use bevy::prelude::*;

use super::{Action, Intent, Situation, UiState};
use crate::character::equipment::{SpriteReq, Weapon};
use crate::character::{ActionState, Character};
use crate::game::state::GameState;
use crate::physics::{PhysicsIO, PhysicsState};
use crate::system_sets::CharacterSet;

pub struct LocalPlayerPlugin;

impl Plugin for LocalPlayerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                describe_player.before(super::read_devices),
                (close_undrawn, move_player, attack)
                    .chain()
                    .after(super::read_devices),
            )
                .in_set(CharacterSet::PreUpdateInput),
        );
    }
}

/// Tells input what it has to know, as long as neither server nor interface do.
fn describe_player(
    state: Option<Res<State<GameState>>>,
    physics_io: Res<PhysicsIO>,
    mut ui: ResMut<UiState>,
    mut situation: ResMut<Situation>,
    mut intent: ResMut<Intent>,
    player: Query<&SpriteReq, With<Character>>,
) {
    ui.main_menu = state.is_some_and(|state| *state.get() != GameState::Playing);
    // Replays turn the player.
    intent.yaw = physics_io.yaw;
    if let Some(sprite) = player.iter().next() {
        situation.weapon = (sprite.weapon != Weapon::None).then_some(0);
        situation.grounded_bee = physics_io.is_bee && physics_io.grounded;
    }
}

/// Nothing draws these yet, and an invisible talk box would swallow all keys.
fn close_undrawn(mut ui: ResMut<UiState>) {
    ui.menu = false;
    ui.talk = false;
    ui.inventory = false;
}

fn move_player(
    mut intent: ResMut<Intent>,
    mut physics_io: ResMut<PhysicsIO>,
    mut physics: ResMut<PhysicsState>,
    player: Query<(&ActionState, &SpriteReq), With<Character>>,
) {
    // Attacks and the like root the character to the spot.
    let is_locked = player
        .iter()
        .any(|(action, sprite)| action.is_movement_locked(sprite.weapon));
    let jump = intent.take_jump();
    let [x, y] = intent.world_force();
    let scale = if is_locked { 0.0 } else { 1.0 };
    physics_io.x_force = x * scale;
    physics_io.y_force = y * scale;
    physics_io.z_force = intent.force[2];
    physics_io.fly = intent.fly;
    physics_io.jump = (physics_io.jump || jump) && !is_locked;
    physics_io.yaw = intent.yaw;
    physics_io.torque = 0.0;
    physics.yaw_vel = 0.0;
}

fn attack(
    mut actions: MessageReader<Action>,
    mut player: Query<&mut ActionState, With<Character>>,
) {
    for action in actions.read() {
        if *action == Action::Attack {
            for mut state in &mut player {
                state.try_transition(ActionState::Attack);
            }
        }
    }
}
