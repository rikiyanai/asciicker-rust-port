//! The connected gamepad.

use bevy::input::gamepad::{GamepadAxis, GamepadButton};
use bevy::prelude::{Entity, Resource};

use super::mapping::{AXES, DEVICE_BUTTONS, Mapping, standard_mapping};

/// The gamepad the game listens to: the first one connected.
#[derive(Resource, Clone, Debug, Default)]
pub struct Gamepad {
    device: Option<(Entity, String)>,
    pub(super) mapping: Mapping,
}

impl Gamepad {
    pub fn connected(&self) -> bool {
        self.device.is_some()
    }

    pub fn name(&self) -> &str {
        self.device.as_ref().map_or("", |(_, name)| name)
    }

    pub fn axes(&self) -> usize {
        self.mapping.axes()
    }

    pub fn buttons(&self) -> usize {
        self.mapping.buttons()
    }

    /// Two bytes per axis and one per button, see `input::mapping`.
    pub fn mapping(&self) -> &[u8] {
        self.mapping.bytes()
    }

    pub fn default_mapping(&self) -> &[u8] {
        self.mapping.default_bytes()
    }

    /// Replaces the mapping if it fits this gamepad.
    pub fn set_mapping(&mut self, bytes: &[u8]) {
        if bytes.len() == self.mapping.bytes().len() {
            self.mapping.set_bytes(bytes);
        }
    }

    pub fn axis_output(&self, axis: usize) -> i16 {
        self.mapping.axis_output(axis)
    }

    pub fn button_output(&self, button: usize) -> i16 {
        self.mapping.button_output(button)
    }

    /// How far every input is pressed: the halves of the axes, then the buttons.
    pub fn input_values(&self) -> &[i16] {
        self.mapping.inputs()
    }

    pub(super) fn is(&self, entity: Entity) -> bool {
        self.device
            .as_ref()
            .is_some_and(|(device, _)| *device == entity)
    }

    pub(super) fn connect(&mut self, entity: Entity, name: String) {
        self.device = Some((entity, name));
        self.mapping = Mapping::new(AXES, DEVICE_BUTTONS, standard_mapping());
    }

    pub(super) fn disconnect(&mut self) {
        *self = Self::default();
    }
}

/// Number of an axis and its value; y grows downwards in the game.
pub(super) fn axis_input(axis: GamepadAxis, value: f32) -> Option<(usize, i16)> {
    let (axis, value) = match axis {
        GamepadAxis::LeftStickX => (0, value),
        GamepadAxis::LeftStickY => (1, -value),
        GamepadAxis::RightStickX => (2, value),
        GamepadAxis::RightStickY => (3, -value),
        GamepadAxis::LeftZ => (4, value),
        GamepadAxis::RightZ => (5, value),
        GamepadAxis::Other(_) => return None,
    };
    Some((axis, to_i16(value)))
}

/// What a button of the device is: a trigger is an axis.
pub(super) enum DeviceInput {
    Axis(usize),
    Button(usize),
}

pub(super) fn button_input(button: GamepadButton) -> Option<DeviceInput> {
    let number = match button {
        GamepadButton::LeftTrigger2 => return Some(DeviceInput::Axis(4)),
        GamepadButton::RightTrigger2 => return Some(DeviceInput::Axis(5)),
        GamepadButton::South => 0,
        GamepadButton::East => 1,
        GamepadButton::West => 2,
        GamepadButton::North => 3,
        GamepadButton::Select => 4,
        GamepadButton::Mode => 5,
        GamepadButton::Start => 6,
        GamepadButton::LeftThumb => 7,
        GamepadButton::RightThumb => 8,
        GamepadButton::LeftTrigger => 9,
        GamepadButton::RightTrigger => 10,
        GamepadButton::DPadUp => 11,
        GamepadButton::DPadDown => 12,
        GamepadButton::DPadLeft => 13,
        GamepadButton::DPadRight => 14,
        GamepadButton::C => 15,
        GamepadButton::Z => 16,
        GamepadButton::Other(_) => return None,
    };
    Some(DeviceInput::Button(number))
}

pub(super) fn to_i16(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * 32767.0) as i16
}
