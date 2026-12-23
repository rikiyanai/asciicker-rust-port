//! Works out how the player wants to move from everything that is held. Port of
//! `PrepareLocalMovementStepIO` in `local_player_authority.cpp`.

use bevy::prelude::KeyCode;

use super::controls::{Input, Role};
use super::state::Layer;

/// Degrees per second.
const TURN_SPEED: f32 = 180.0;
/// Dragging over the whole width of the window turns by so many degrees.
const DRAG_TURN: f32 = 200.0;
/// Share of the way to the dragged angle that is made in one second.
const DRAG_EASE: f64 = 20.0;
/// A longer frame moves nobody.
const STALL_US: u64 = 500_000;
const MAX_TURN_SECONDS: f32 = 0.25;

impl Input<'_> {
    pub(super) fn move_player(&mut self) {
        let last = self.controls.last_update.replace(self.now);
        let elapsed = self.now.saturating_sub(last.unwrap_or(self.now));
        let is_stalled = elapsed > STALL_US;
        let elapsed = if is_stalled { 0 } else { elapsed };
        let look_yaw = std::mem::take(&mut self.controls.look_yaw);

        if self.ui.layer() == Layer::MainMenu {
            self.intent.force = [0.0; 3];
            self.intent.jump = false;
            return;
        }

        let [mut x, mut y] = [0.0f32; 2];
        let mut is_walking = false;
        let mut side = None;
        let mut dragged_yaw = None;
        for (id, contact) in self.controls.contacts.iter().enumerate() {
            match contact.role {
                Role::Walk => {
                    is_walking = true;
                    [x, y] = if id == 0 {
                        self.force_towards(contact.position)
                    } else {
                        self.force_of_finger(contact.from, contact.position)
                    };
                    let length = (x * x + y * y).sqrt();
                    if length > 1.0 {
                        x /= length;
                        y /= length;
                    }
                }
                Role::Drag { start_yaw } => {
                    let moved = contact.position[0] - contact.from[0];
                    let sensitivity = DRAG_TURN / self.screen.size[0] as f32;
                    let target = start_yaw - sensitivity * moved as f32;
                    let missing = target - self.intent.yaw;
                    let share = (elapsed as f64 * 0.000001 * DRAG_EASE).min(1.0);
                    dragged_yaw = Some((self.intent.yaw as f64 + missing as f64 * share) as f32);
                }
                Role::Turn { side: turn } => side = Some(side.unwrap_or(0) + turn),
                _ => {}
            }
        }
        if self.ui.first_person && dragged_yaw.is_none() && side.is_none() && look_yaw.abs() > 1e-4
        {
            dragged_yaw = Some(self.intent.yaw + look_yaw);
        }

        let mut z = 0.0;
        let mut torque = side.unwrap_or(0).signum() as f32;
        if !self.ui.talk {
            if !is_walking {
                [x, y] = self.force_of_keys();
            }
            if self.ui.layer() == Layer::World && !self.controls.pad_holds_item {
                x += pad_step(self.pad_axis(0));
                y -= pad_step(self.pad_axis(1));
            }
            if side.is_none() && dragged_yaw.is_none() {
                torque = self.direction(
                    &[
                        KeyCode::Insert,
                        KeyCode::PageDown,
                        KeyCode::F2,
                        KeyCode::KeyE,
                    ],
                    &[KeyCode::Delete, KeyCode::PageUp, KeyCode::F1, KeyCode::KeyQ],
                );
            }
            if self.intent.fly {
                z = self.direction(&[KeyCode::Digit2], &[KeyCode::KeyX]);
            }
        }
        if self.ui.layer() == Layer::World {
            torque += pad_step(self.pad_axis(4) - self.pad_axis(5));
        }

        let [scripted_x, scripted_y, share] = self.intent.scripted;
        x = x * (1.0 - share) + scripted_x;
        y = y * (1.0 - share) + scripted_y;

        if self.situation.grounded_bee {
            let length = (x * x + y * y).sqrt();
            if length > 0.5 {
                let scale = 0.5 / length;
                x *= scale;
                y *= scale;
            }
        }
        let yaw = dragged_yaw.unwrap_or_else(|| {
            // A slow machine must still be able to turn.
            let seconds = if is_stalled {
                MAX_TURN_SECONDS
            } else {
                (elapsed as f32 * 0.000001).min(MAX_TURN_SECONDS)
            };
            if torque.abs() > 0.001 {
                self.intent.yaw + torque * TURN_SPEED * seconds
            } else {
                self.intent.yaw
            }
        });
        self.intent.force = [x, y, z].map(round_force);
        self.intent.yaw = round_yaw(yaw);
    }

    /// The mouse pulls the player away from the middle of the view.
    fn force_towards(&self, position: [i32; 2]) -> [f32; 2] {
        let [width, height] = self.screen.size;
        let shift = self.areas.scene_shift as f32 / self.screen.cells[0] as f32;
        [
            2.0 * ((position[0] * 2 - width) as f32 / width as f32 - shift),
            2.0 * ((height - position[1] * 2) as f32 / height as f32),
        ]
    }

    fn force_of_finger(&self, from: [i32; 2], to: [i32; 2]) -> [f32; 2] {
        let width = self.screen.size[0] as f32;
        [
            (4 * (to[0] - from[0])) as f32 / width,
            (4 * (from[1] - to[1])) as f32 / width,
        ]
    }

    fn force_of_keys(&self) -> [f32; 2] {
        use KeyCode::*;
        let [x, y] = if self.ui.inventory {
            // The arrow keys select items.
            [
                self.direction(&[KeyD], &[KeyA]),
                self.direction(&[KeyW], &[KeyS]),
            ]
        } else {
            [
                self.direction(&[ArrowRight, KeyD], &[ArrowLeft, KeyA]),
                self.direction(&[ArrowUp, KeyW], &[ArrowDown, KeyS]),
            ]
        };
        let is_slow = self.any_held(&[ShiftLeft, ShiftRight]);
        let mut speed = if is_slow { 0.5 } else { 1.0 };
        let length = (x * x + y * y).sqrt();
        if length > 0.0 {
            speed /= length;
        }
        [x * speed, y * speed]
    }

    fn any_held(&self, keys: &[KeyCode]) -> bool {
        keys.iter().any(|key| self.controls.keys.contains(key))
    }

    fn direction(&self, positive: &[KeyCode], negative: &[KeyCode]) -> f32 {
        self.any_held(positive) as i32 as f32 - self.any_held(negative) as i32 as f32
    }

    fn pad_axis(&self, axis: usize) -> i32 {
        match self.pad {
            Some(pad) if !self.controls.unfocused => pad.axis_output(axis) as i32,
            _ => 0,
        }
    }
}

/// Position of a stick in 32 steps to either side.
fn pad_step(value: i32) -> f32 {
    (value / 1024) as f32 / 32.0
}

/// Forces are sent as whole numbers from -127 to 127.
fn round_force(force: f32) -> f32 {
    (force.clamp(-1.0, 1.0) * 127.0).round() / 127.0
}

/// Angles are sent in hundredths of a degree.
fn round_yaw(yaw: f32) -> f32 {
    let mut yaw = yaw;
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    while yaw < -180.0 {
        yaw += 360.0;
    }
    (yaw * 100.0).round() / 100.0
}
