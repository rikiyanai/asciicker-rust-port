//! Translates the axes and buttons of a gamepad into the 6 axes and 15 buttons the
//! game knows. Port of `gamepad.cpp` without its screen.
//!
//! Every input has one byte in the mapping. Input `2 * axis` is the negative half of
//! an axis, `2 * axis + 1` the positive half; the buttons follow after the axes.
//!
//! - `0xFF`: not used.
//! - bit 7: the output is a button, else an axis. Bit 6: negated. Low 6 bits: number.
//! - `0xFE`, `0xFD`, `0xFC` on both halves of an axis: the axis is a hat switch that
//!   stands for the left stick, the right stick or the directional pad.
//! - The same byte on both halves of an axis: a trigger that rests at one end.
//!
//! Outputs are numbered like SDL's game controller: axes left x, left y, right x,
//! right y, left trigger, right trigger (y grows downwards); buttons A, B, X, Y, back,
//! guide, start, left stick, right stick, left shoulder, right shoulder, up, down,
//! left, right.

use std::f32::consts::PI;

pub const AXES: usize = 6;
pub const BUTTONS: usize = 15;

const UNUSED: u8 = 0xFF;
const HAT_LEFT_STICK: u8 = 0xFE;
const HAT_RIGHT_STICK: u8 = 0xFD;
const HAT_PAD: u8 = 0xFC;
const TO_BUTTON: u8 = 0x80;
const NEGATE: u8 = 0x40;
const NUMBER: u8 = 0x3F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadOutput {
    Axis(usize, i16),
    Button(usize, i16),
}

/// A gamepad with its mapping, the state of its inputs and what comes out.
#[derive(Clone, Debug, Default)]
pub struct Mapping {
    axes: usize,
    default_bytes: Vec<u8>,
    bytes: Vec<u8>,
    /// Halves of the axes and buttons, none negative.
    inputs: Vec<i16>,
    raw_axes: Vec<i16>,
    axis_output: [i16; AXES],
    button_output: [i16; BUTTONS],
}

/// Buttons SDL knows of a gamepad. Those after `BUTTONS` do nothing until mapped.
pub const DEVICE_BUTTONS: usize = 21;

/// The mapping of a gamepad whose axes and buttons already have SDL's order.
pub fn standard_mapping() -> Vec<u8> {
    let axes = (0..AXES as u8).flat_map(|axis| {
        // Triggers have no negative half.
        let negative = if axis < 4 { axis | NEGATE } else { UNUSED };
        [negative, axis]
    });
    let buttons = (0..DEVICE_BUTTONS as u8).map(|button| {
        if (button as usize) < BUTTONS {
            button | TO_BUTTON
        } else {
            UNUSED
        }
    });
    axes.chain(buttons).collect()
}

impl Mapping {
    pub fn new(axes: usize, buttons: usize, bytes: Vec<u8>) -> Self {
        assert_eq!(bytes.len(), 2 * axes + buttons);
        let mut mapping = Self {
            axes,
            default_bytes: bytes.clone(),
            inputs: vec![0; bytes.len()],
            raw_axes: vec![0; axes],
            bytes,
            ..Default::default()
        };
        mapping.update_all();
        mapping
    }

    pub fn axes(&self) -> usize {
        self.axes
    }

    pub fn buttons(&self) -> usize {
        self.bytes.len() - 2 * self.axes
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn default_bytes(&self) -> &[u8] {
        &self.default_bytes
    }

    /// Replaces the mapping. `bytes` must have one entry per input.
    pub fn set_bytes(&mut self, bytes: &[u8]) {
        self.bytes.copy_from_slice(bytes);
        self.update_all();
    }

    pub fn inputs(&self) -> &[i16] {
        &self.inputs
    }

    /// Where an axis is, before its mapping.
    pub fn raw_axis(&self, axis: usize) -> i16 {
        self.raw_axes[axis]
    }

    pub fn axis_output(&self, axis: usize) -> i16 {
        self.axis_output[axis]
    }

    pub fn button_output(&self, button: usize) -> i16 {
        self.button_output[button]
    }

    /// Takes a new axis position and returns the outputs that change.
    pub fn set_axis(&mut self, axis: usize, value: i16) -> Vec<PadOutput> {
        let mut changed = Vec::new();
        if axis >= self.axes {
            return changed;
        }
        self.raw_axes[axis] = value;
        let byte = self.bytes[2 * axis];
        if (HAT_PAD..UNUSED).contains(&byte) {
            self.update(byte, &mut changed);
            return changed;
        }
        let negative = value.saturating_neg().max(0);
        self.set_input(2 * axis, negative, &mut changed);
        self.set_input(2 * axis + 1, value.max(0), &mut changed);
        changed
    }

    /// Takes a new button position, 0 to 32767, and returns the outputs that change.
    pub fn set_button(&mut self, button: usize, value: i16) -> Vec<PadOutput> {
        let mut changed = Vec::new();
        if button < self.buttons() {
            self.set_input(2 * self.axes + button, value.max(0), &mut changed);
        }
        changed
    }

    fn set_input(&mut self, input: usize, value: i16, changed: &mut Vec<PadOutput>) {
        if self.inputs[input] != value {
            self.inputs[input] = value;
            let byte = self.bytes[input];
            if byte < HAT_PAD {
                self.update(byte, changed);
            }
        }
    }

    /// Recomputes the outputs a mapping byte leads to.
    fn update(&mut self, byte: u8, changed: &mut Vec<PadOutput>) {
        match byte {
            HAT_LEFT_STICK => (0..2).for_each(|axis| self.update_axis(axis, changed)),
            HAT_RIGHT_STICK => (2..4).for_each(|axis| self.update_axis(axis, changed)),
            HAT_PAD => (11..15).for_each(|button| self.update_button(button, changed)),
            UNUSED => {}
            _ if byte & TO_BUTTON != 0 => {
                self.update_button((byte & NUMBER) as usize, changed);
            }
            _ => self.update_axis((byte & NUMBER) as usize, changed),
        }
    }

    fn update_all(&mut self) {
        let mut changed = Vec::new();
        (0..AXES).for_each(|axis| self.update_axis(axis, &mut changed));
        (0..BUTTONS).for_each(|button| self.update_button(button, &mut changed));
    }

    fn update_axis(&mut self, axis: usize, changed: &mut Vec<PadOutput>) {
        let mut sum = 0;
        for (input, &byte) in self.bytes.iter().enumerate() {
            let is_half = input < 2 * self.axes;
            match byte {
                UNUSED => {}
                HAT_PAD..UNUSED => {
                    let first_axis = if byte == HAT_LEFT_STICK { 0 } else { 2 };
                    if input % 2 == 1 || byte == HAT_PAD || axis / 2 * 2 != first_axis {
                        continue;
                    }
                    if let Some([x, y]) = self.hat(input / 2) {
                        sum += if axis.is_multiple_of(2) { x } else { y };
                    }
                }
                _ if byte & TO_BUTTON != 0 || (byte & NUMBER) as usize != axis => {}
                _ => {
                    let is_trigger = is_half && self.bytes[input & !1] == self.bytes[input | 1];
                    let value = if !is_trigger {
                        self.inputs[input] as i32
                    } else if input % 2 == 0 {
                        let [negative, positive] =
                            [input, input + 1].map(|half| self.inputs[half] as i32);
                        (positive - negative + 32768) / 2
                    } else {
                        // Counted with the other half.
                        0
                    };
                    sum += if byte & NEGATE != 0 { -value } else { value };
                }
            }
        }
        let value = sum.clamp(-32767, 32767) as i16;
        if axis < AXES && self.axis_output[axis] != value {
            self.axis_output[axis] = value;
            changed.push(PadOutput::Axis(axis, value));
        }
    }

    fn update_button(&mut self, button: usize, changed: &mut Vec<PadOutput>) {
        let mut sum = 0;
        for (input, &byte) in self.bytes.iter().enumerate() {
            if byte == HAT_PAD {
                if input % 2 == 0
                    && let Some([x, y]) = self.hat(input / 2)
                {
                    sum += match button {
                        11 => (-y).max(0),
                        12 => y.max(0),
                        13 => (-x).max(0),
                        14 => x.max(0),
                        _ => 0,
                    };
                }
            } else if byte < HAT_PAD && byte & TO_BUTTON != 0 && (byte & NUMBER) as usize == button
            {
                let value = self.inputs[input] as i32;
                sum += if byte & NEGATE != 0 { -value } else { value };
            }
        }
        let value = sum.clamp(0, 32767) as i16;
        if button < BUTTONS && self.button_output[button] != value {
            self.button_output[button] = value;
            changed.push(PadOutput::Button(button, value));
        }
    }

    /// Direction of a hat switch, whose axis goes around the circle in 7/8 of its range.
    /// The lowest value means that it is released.
    fn hat(&self, axis: usize) -> Option<[i32; 2]> {
        if self.raw_axes[axis] == i16::MIN {
            return None;
        }
        let position = (self.raw_axes[axis] as i32 + 32767) * 7 / 8 - 32767;
        let angle = position as f32 * PI / 32767.0;
        Some([
            -((32767.0 * angle.sin()) as i32),
            (32767.0 * angle.cos()) as i32,
        ])
    }
}
