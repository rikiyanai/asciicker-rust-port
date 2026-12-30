//! Player input: keyboard, mouse, fingers and gamepad become `Action`s and an `Intent`.
//!
//! Input carries out no rules. It opens and closes what decides where the next event
//! goes (`UiState`) and leaves everything else to those who read the actions.

pub mod action;
pub mod controls;
pub mod gamepad;
pub mod keyboard;
pub mod mapping;
mod movement;
pub mod state;

#[cfg(test)]
mod tests;

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::gamepad::{GamepadConnection, RawGamepadEvent};
use bevy::input::touch::TouchPhase;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, WindowEvent};

pub use action::{Action, Cursor, Intent, Phase, ScreenInput, ScreenKey, Switch};
pub use controls::{Controls, Input, KeyEvent, Screen};
pub use gamepad::Gamepad;
pub use keyboard::OnScreenKeyboard;
pub use state::{InputSettings, Layer, Pickup, Situation, UiAreas, UiState, UiTarget};

use crate::system_sets::CharacterSet;
use crate::ui;
use crate::window::CellLayout;
use gamepad::DeviceInput;
use mapping::PadOutput;

/// Fingers the game follows.
const FINGERS: usize = 3;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WindowEvent>()
            .add_message::<RawGamepadEvent>()
            .add_message::<Action>()
            .init_resource::<Controls>()
            .init_resource::<UiState>()
            .init_resource::<UiAreas>()
            .init_resource::<Situation>()
            .init_resource::<InputSettings>()
            .init_resource::<OnScreenKeyboard>()
            .init_resource::<Gamepad>()
            .init_resource::<Intent>()
            .init_resource::<Screen>()
            .add_systems(
                PreUpdate,
                (update_screen, read_devices, show_switches, capture_mouse)
                    .chain()
                    .in_set(CharacterSet::PreUpdateInput)
                    .after(bevy::input::InputSystems),
            );
    }
}

/// The resources that events change or depend on.
#[derive(SystemParam)]
struct InputParams<'w> {
    controls: ResMut<'w, Controls>,
    ui: ResMut<'w, UiState>,
    keyboard: ResMut<'w, OnScreenKeyboard>,
    gamepad: ResMut<'w, Gamepad>,
    intent: ResMut<'w, Intent>,
    situation: Res<'w, Situation>,
    settings: Res<'w, InputSettings>,
    areas: Res<'w, UiAreas>,
    screen: Res<'w, Screen>,
    time: Res<'w, Time<Real>>,
}

impl InputParams<'_> {
    fn input<'a>(&'a mut self, actions: &'a mut Vec<Action>) -> Input<'a> {
        Input {
            controls: &mut self.controls,
            ui: &mut self.ui,
            keyboard: &mut self.keyboard,
            pad: self.gamepad.connected().then_some(&self.gamepad.mapping),
            intent: &mut self.intent,
            situation: &self.situation,
            settings: *self.settings,
            areas: &self.areas,
            screen: *self.screen,
            now: self.time.elapsed().as_micros() as u64,
            actions,
        }
    }
}

impl From<CellLayout> for Screen {
    fn from(layout: CellLayout) -> Self {
        Self {
            size: layout.window.map(|size| size as i32),
            cells: layout.grid.map(|size| size as i32),
            font: [layout.cell_px as i32; 2],
            origin: layout.origin().map(|size| size as i32),
        }
    }
}

fn update_screen(mut screen: ResMut<Screen>, layout: Option<Res<CellLayout>>) {
    if let Some(layout) = layout {
        screen.set_if_neq((*layout).into());
    }
}

/// Where the mouse is and which touch belongs to which contact.
#[derive(Default)]
struct Pointers {
    cursor: [i32; 2],
    fingers: [Option<u64>; FINGERS],
}

fn read_devices(
    mut params: InputParams,
    mut window_events: MessageReader<WindowEvent>,
    mut pad_events: MessageReader<RawGamepadEvent>,
    windows: Query<&Window>,
    mut pointers: Local<Pointers>,
    mut actions: Local<Vec<Action>>,
    mut writer: MessageWriter<Action>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    #[cfg(target_arch = "wasm32")]
    let ratio = std::cell::OnceCell::new();
    let to_pixel = |position: Vec2| {
        #[cfg(target_arch = "wasm32")]
        let scale = scale * *ratio.get_or_init(crate::web::pointer_ratio);
        (position * scale).floor().as_ivec2().to_array()
    };

    if params.screen.is_changed() {
        params.input(&mut actions).clear();
    }
    for event in window_events.read() {
        // Raw mouse motion and key repeats can arrive after focus loss cleared the controls.
        // Resume at the focus event, even when it shares a frame with the first new input.
        // Clicks and touches count: in a browser they come before the focus that they bring back.
        let is_stray = matches!(
            event,
            WindowEvent::MouseMotion(_) | WindowEvent::KeyboardInput(_)
        );
        if params.controls.unfocused && is_stray {
            continue;
        }
        let looks_around = looks_around(&params.ui);
        let mut input = params.input(&mut actions);
        match event {
            WindowEvent::KeyboardInput(key) => input.key(KeyEvent {
                key: key.key_code,
                down: key.state == ButtonState::Pressed,
                repeat: key.repeat,
                text: key.text.as_deref(),
            }),
            WindowEvent::MouseButtonInput(event) => {
                input.mouse_button(
                    event.button,
                    event.state == ButtonState::Pressed,
                    pointers.cursor,
                );
            }
            WindowEvent::CursorMoved(event) if !looks_around => {
                pointers.cursor = to_pixel(event.position);
                input.mouse_moved(pointers.cursor);
            }
            WindowEvent::MouseMotion(event) if looks_around => {
                input.mouse_look(event.delta.to_array());
            }
            WindowEvent::MouseWheel(event) if event.y != 0.0 => input.mouse_wheel(event.y > 0.0),
            WindowEvent::TouchInput(event) => {
                let phase = match event.phase {
                    TouchPhase::Started => Phase::Begin,
                    TouchPhase::Moved => Phase::Move,
                    TouchPhase::Ended => Phase::End,
                    TouchPhase::Canceled => Phase::Cancel,
                };
                let wanted = (phase != Phase::Begin).then_some(event.id);
                let Some(slot) = pointers.fingers.iter().position(|&finger| finger == wanted)
                else {
                    continue;
                };
                pointers.fingers[slot] =
                    matches!(phase, Phase::Begin | Phase::Move).then_some(event.id);
                input.touch(slot + 1, phase, to_pixel(event.position));
            }
            WindowEvent::WindowFocused(event) => {
                input.focus(event.focused);
                if !event.focused {
                    pointers.fingers = Default::default();
                }
            }
            _ => {}
        }
    }
    for event in pad_events.read() {
        for output in read_pad(&mut params, event, &mut actions) {
            params.input(&mut actions).pad_output(output);
        }
    }
    params.input(&mut actions).update();
    writer.write_batch(actions.drain(..));
}

/// Updates the gamepad and returns what comes out of its mapping.
fn read_pad(
    params: &mut InputParams,
    event: &RawGamepadEvent,
    actions: &mut Vec<Action>,
) -> Vec<PadOutput> {
    match event {
        RawGamepadEvent::Connection(event) => {
            let mounted = match &event.connection {
                GamepadConnection::Connected { name, .. } if !params.gamepad.connected() => {
                    params.gamepad.connect(event.gamepad, name.clone());
                    true
                }
                GamepadConnection::Disconnected if params.gamepad.is(event.gamepad) => {
                    params.gamepad.disconnect();
                    false
                }
                _ => return Vec::new(),
            };
            params.input(actions).pad_mounted(mounted);
        }
        RawGamepadEvent::Axis(event) if params.gamepad.is(event.gamepad) => {
            if let Some((axis, value)) = gamepad::axis_input(event.axis, event.value) {
                return params.gamepad.mapping.set_axis(axis, value);
            }
        }
        RawGamepadEvent::Button(event) if params.gamepad.is(event.gamepad) => {
            let value = gamepad::to_i16(event.value);
            match gamepad::button_input(event.button) {
                Some(DeviceInput::Axis(axis)) => {
                    return params.gamepad.mapping.set_axis(axis, value);
                }
                Some(DeviceInput::Button(button)) => {
                    return params.gamepad.mapping.set_button(button, value);
                }
                None => {}
            }
        }
        _ => {}
    }
    Vec::new()
}

/// Whether the mouse turns the view instead of moving a cursor.
fn looks_around(ui: &UiState) -> bool {
    ui.first_person && ui.layer() == Layer::World
}

/// Hands what is open on to the widgets, and where they are back to the contacts.
fn show_switches(
    state: Res<UiState>,
    shown: Option<ResMut<ui::UiState>>,
    mut areas: ResMut<UiAreas>,
) {
    let Some(mut shown) = shown else {
        return;
    };
    areas.scene_shift = shown.scene_shift;
    let is_menu_open = state.layer() != Layer::World;
    *shown = ui::UiState {
        show_inventory: state.inventory,
        show_minimap: state.minimap,
        has_touch: state.has_touch,
        clean_view: state.clean_view,
        show_player_list: state.player_list,
        show_buttons: !is_menu_open,
        is_menu_open,
        is_talking: state.talk,
        pickup_focus: state.pickup_highlight,
        ..shown.clone()
    };
}

fn capture_mouse(ui: Res<UiState>, mut cursors: Query<&mut CursorOptions>) {
    let looks_around = looks_around(&ui);
    let grab_mode = if looks_around {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    for mut cursor in &mut cursors {
        if cursor.grab_mode != grab_mode {
            cursor.grab_mode = grab_mode;
            cursor.visible = !looks_around;
        }
    }
}
