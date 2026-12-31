//! Turns the events of keyboard, mouse, fingers and gamepad into actions and into the
//! movement the player wants. Port of `game_input.cpp`.

use std::collections::HashSet;

use bevy::prelude::{KeyCode, MouseButton, Resource};

use super::action::{Action, Cursor, Intent, Phase, ScreenInput, ScreenKey, Switch};
use super::keyboard::{Cap, OnScreenKeyboard};
use super::mapping::{BUTTONS, Mapping, PadOutput};
use super::state::{
    BAR_HEIGHT, BAR_WIDTH, InputSettings, Layer, Situation, TURN_WIDTH, UiAreas, UiState, UiTarget,
};

/// Mouse and three fingers.
const CONTACTS: usize = 4;
const MOUSE: usize = 0;

const REPEAT_DELAY_US: u64 = 500_000;
const PAD_REPEAT_US: u64 = 50_000;
const TYPE_REPEAT_US: u64 = 30_000;
const DOUBLE_TAP_US: u64 = 350_000;
const ATTACK_COOLDOWN_US: u64 = 500_000;
const PICKUP_COOLDOWN_US: u64 = 400_000;
/// From here on a mapped button counts as pressed.
const PRESSED: i16 = 16384;

/// Degrees the view turns per unit of mouse movement in first person.
const LOOK_SPEED: f32 = 0.15;
/// Degrees per key press in first person.
const LOOK_STEP: f32 = 5.0;
const MAX_PITCH: f32 = 85.0;

/// Cells that a finger goes to the side to wipe the minimap away, and up or down to walk.
const WIPE: i32 = 3;
const WALK: i32 = 2;

/// Size of the window and of the grid in it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// In physical pixels.
    pub size: [i32; 2],
    pub cells: [i32; 2],
    pub font: [i32; 2],
    /// Pixel at which the grid starts.
    pub origin: [i32; 2],
}

impl Screen {
    /// The cell under a pixel. The margins are outside of the grid.
    pub fn cell(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        [
            (x - self.origin[0]).div_euclid(self.font[0].max(1)),
            self.cells[1] - 1 - (y - self.origin[1]).div_euclid(self.font[1].max(1)),
        ]
    }
}

/// What a contact does until it ends.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Role {
    #[default]
    Dead,
    /// Walks towards the contact, or as far as a finger has moved.
    Walk,
    /// Turns the player by moving sideways.
    Drag {
        start_yaw: f32,
    },
    /// Turns the player to one side for as long as it lasts.
    Turn {
        side: i32,
    },
    /// Rests on the player or the talk box.
    Character,
    KeyCap(Cap),
    Row(usize),
    /// On the minimap: wipes it away to the side, or walks after all.
    Minimap,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Contact {
    pub role: Role,
    pub from: [i32; 2],
    pub position: [i32; 2],
    /// The mouse button it started with.
    pub button: Option<MouseButton>,
}

#[derive(Clone, Copy, Debug)]
struct TypeRepeat {
    cap: Cap,
    char: Option<u8>,
    since: u64,
}

#[derive(Clone, Copy, Debug)]
struct PadRepeat {
    button: usize,
    since: u64,
}

/// Everything input remembers between two events.
#[derive(Resource, Clone, Debug, Default)]
pub struct Controls {
    pub(super) keys: HashSet<KeyCode>,
    pub(super) contacts: [Contact; CONTACTS],
    mouse_buttons: HashSet<MouseButton>,
    type_repeat: Option<TypeRepeat>,
    pad_pressed: [bool; BUTTONS],
    pad_repeat: Option<PadRepeat>,
    /// The gamepad holds an item of the inventory, which is used on release.
    pub(super) pad_holds_item: bool,
    pub(super) unfocused: bool,
    /// Degrees to turn that came from looking around in first person.
    pub(super) look_yaw: f32,
    last_tap: Option<u64>,
    last_attack: Option<u64>,
    last_auto_pickup: Option<u64>,
    pub(super) last_update: Option<u64>,
}

/// A key press or release with the text it produces.
#[derive(Clone, Copy, Debug)]
pub struct KeyEvent<'a> {
    pub key: KeyCode,
    pub down: bool,
    pub repeat: bool,
    pub text: Option<&'a str>,
}

/// All that is needed to work through the events of a frame.
pub struct Input<'a> {
    pub controls: &'a mut Controls,
    pub ui: &'a mut UiState,
    pub keyboard: &'a mut OnScreenKeyboard,
    pub pad: Option<&'a Mapping>,
    pub intent: &'a mut Intent,
    pub situation: &'a Situation,
    pub settings: InputSettings,
    pub areas: &'a UiAreas,
    pub screen: Screen,
    /// Microseconds.
    pub now: u64,
    pub actions: &'a mut Vec<Action>,
}

impl Input<'_> {
    // --- Keyboard ---

    pub fn key(&mut self, event: KeyEvent) {
        let KeyEvent {
            key, down, repeat, ..
        } = event;
        if !down {
            self.release_key(key);
            return;
        }
        // The keys for debugging.
        if self.is_held(KeyCode::AltLeft)
            && (self.is_held(KeyCode::ControlLeft) || self.is_held(KeyCode::ControlRight))
        {
            return;
        }
        // Typing a grave accent is not meant to change the weather.
        let next_weather =
            key == KeyCode::F3 || key == KeyCode::Backquote && !(self.ui.talk || self.ui.main_menu);
        let has_modifier = [
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]
        .iter()
        .any(|&modifier| self.is_held(modifier));
        match key {
            KeyCode::NumpadAdd => self.actions.push(Action::GlyphSize(1)),
            KeyCode::NumpadSubtract => self.actions.push(Action::GlyphSize(-1)),
            KeyCode::Equal if has_modifier => self.actions.push(Action::GlyphSize(1)),
            KeyCode::Minus if has_modifier => self.actions.push(Action::GlyphSize(-1)),
            KeyCode::F11 if !repeat => self.actions.push(Action::FullScreen),
            KeyCode::F11 => {}
            KeyCode::F10 if !repeat => self.actions.push(Action::Screenshot),
            _ => {
                if next_weather && !repeat {
                    self.actions.push(Action::NextWeather);
                }
                if self.ui.layer() == Layer::World {
                    self.world_key(key, repeat);
                } else {
                    self.screen_key(key, repeat);
                }
            }
        }
        if let Some(char) = typed_char(&event) {
            if self.ui.layer() == Layer::World {
                self.world_char(char, repeat);
            } else if (32..127).contains(&char) {
                self.screen(ScreenInput::Char(char));
            }
        }
    }

    fn is_held(&self, key: KeyCode) -> bool {
        self.controls.keys.contains(&key)
    }

    fn release_key(&mut self, key: KeyCode) {
        self.controls.keys.remove(&key);
        self.keyboard.keys.remove(&key);
    }

    fn hold_key(&mut self, key: KeyCode) {
        self.controls.keys.insert(key);
        self.keyboard.keys.insert(key);
    }

    fn screen(&mut self, input: ScreenInput) {
        self.actions.push(Action::Screen(input));
    }

    fn screen_key(&mut self, key: KeyCode, repeat: bool) {
        // Modifiers count everywhere.
        if is_modifier(key) {
            self.hold_key(key);
        }
        let screen_key = match key {
            KeyCode::ArrowUp => ScreenKey::Up,
            KeyCode::ArrowDown => ScreenKey::Down,
            KeyCode::ArrowLeft => ScreenKey::Left,
            KeyCode::ArrowRight => ScreenKey::Right,
            KeyCode::Enter | KeyCode::NumpadEnter => ScreenKey::Enter,
            KeyCode::Escape => ScreenKey::Escape,
            KeyCode::Backspace => ScreenKey::Backspace,
            KeyCode::Delete => ScreenKey::Delete,
            KeyCode::Home => ScreenKey::Home,
            KeyCode::End => ScreenKey::End,
            KeyCode::PageUp => ScreenKey::PageUp,
            KeyCode::PageDown => ScreenKey::PageDown,
            KeyCode::Tab => ScreenKey::Tab,
            _ => return,
        };
        if !repeat || matches!(screen_key, ScreenKey::Backspace | ScreenKey::Delete) {
            self.screen(ScreenInput::Key(screen_key));
        }
    }

    fn world_key(&mut self, key: KeyCode, repeat: bool) {
        self.stop_typing();
        let talk = self.ui.talk;
        match key {
            KeyCode::Escape if !repeat => {
                for contact in &mut self.controls.contacts {
                    contact.role = Role::Dead;
                }
                if talk {
                    self.close_talk();
                } else if self.ui.inventory {
                    self.switch_inventory(false);
                }
            }
            KeyCode::Tab if !repeat => self.tab(),
            KeyCode::F9 if !repeat => {
                self.ui.clean_view = !self.ui.clean_view;
                self.switched(Switch::CleanView, self.ui.clean_view);
            }
            KeyCode::F4 if !repeat => self.toggle_first_person(),
            KeyCode::BracketLeft if !talk => self.actions.push(Action::PlacementHeight(-1)),
            KeyCode::BracketRight if !talk => self.actions.push(Action::PlacementHeight(1)),
            KeyCode::KeyM if !talk && !repeat => self.show_minimap(!self.ui.minimap),
            KeyCode::Space if !talk && !repeat => self.intent.jump = true,
            _ => {}
        }
        self.hold_key(key);

        let phrase = [KeyCode::F5, KeyCode::F6, KeyCode::F7, KeyCode::F8]
            .iter()
            .position(|&phrase_key| phrase_key == key);
        if let Some(phrase) = phrase {
            if !repeat {
                self.actions.push(if !talk {
                    Action::Say(phrase)
                } else if self.keyboard.shift().contains(&true) {
                    self.ui.talk_empty = false;
                    Action::RecallPhrase(phrase)
                } else {
                    Action::StorePhrase(phrase)
                });
            }
        } else if talk {
            let cursor = match key {
                KeyCode::ArrowLeft => Cursor::Left,
                KeyCode::ArrowRight => Cursor::Right,
                KeyCode::ArrowUp => Cursor::Up,
                KeyCode::ArrowDown => Cursor::Down,
                KeyCode::Home => Cursor::LineStart,
                KeyCode::End => Cursor::LineEnd,
                KeyCode::PageUp => Cursor::TextStart,
                KeyCode::PageDown => Cursor::TextEnd,
                _ => return,
            };
            self.actions.push(Action::Cursor(cursor));
        } else if self.ui.inventory {
            match key {
                KeyCode::ArrowUp | KeyCode::ArrowLeft => self.actions.push(Action::MoveFocus(-1)),
                KeyCode::ArrowDown | KeyCode::ArrowRight => {
                    self.actions.push(Action::MoveFocus(1));
                }
                _ => {}
            }
        }
    }

    /// Opens the talk box, sends its text or closes it if there is none.
    fn tab(&mut self) {
        if !self.ui.talk {
            self.open_talk(false);
        } else if self.ui.talk_empty {
            self.close_talk();
        } else {
            self.send_talk();
            self.close_keyboard();
        }
    }

    fn world_char(&mut self, char: u8, repeat: bool) {
        if self.ui.talk {
            self.type_char(char);
            return;
        }
        // Only looking around in first person goes on while a key is held.
        if self.ui.first_person {
            match char.to_ascii_lowercase() {
                b't' => self.look_up(LOOK_STEP),
                b'g' => self.look_up(-LOOK_STEP),
                b'h' => self.controls.look_yaw -= LOOK_STEP,
                b'l' => self.controls.look_yaw += LOOK_STEP,
                _ => {}
            }
        }
        if repeat {
            return;
        }
        match char.to_ascii_lowercase() {
            b'r' => self.attack(),
            b'\\' | b'|' => self.open_menu(true),
            b'0' | b'y' if self.ui.inventory => self.actions.push(Action::DropFocused),
            b'f' => {
                self.intent.fly = !self.intent.fly;
                self.switched(Switch::Fly, self.intent.fly);
            }
            b'j' => self.toggle_skis(),
            b'v' => self.toggle_first_person(),
            b'b' | b'i' => self.switch_inventory(!self.ui.inventory),
            b'u' if self.ui.inventory => self.actions.push(Action::UseFocused),
            b'p' if self.situation.placeable => self.actions.push(Action::PlaceHeld),
            b'p' if self.ui.inventory => self.actions.push(Action::PlaceFocused),
            // Takes the block in hand first.
            b'p' if self.situation.carries_block => self.actions.push(Action::PlaceHeld),
            b'k' => self.actions.push(Action::NextSkin),
            digit @ b'1'..=b'9' => self.pick_up((digit - b'1') as usize),
            _ => {}
        }
    }

    // --- What several devices can do ---

    fn switched(&mut self, switch: Switch, on: bool) {
        self.actions.push(Action::Switched(switch, on));
    }

    fn show_minimap(&mut self, on: bool) {
        self.ui.minimap = on;
        self.switched(Switch::Minimap, on);
    }

    fn toggle_skis(&mut self) {
        if let Some(pair) = self.situation.ski_pickup
            && !self.situation.has_skis
        {
            self.actions.push(Action::PickUp(pair));
            return;
        }
        if !self.situation.rides {
            self.intent.ski = !self.intent.ski;
            self.switched(Switch::Ski, self.intent.ski);
        }
    }

    fn toggle_first_person(&mut self) {
        self.ui.first_person = !self.ui.first_person;
        if !self.ui.first_person {
            self.ui.pitch = 0.0;
            self.controls.look_yaw = 0.0;
        }
        self.switched(Switch::FirstPerson, self.ui.first_person);
    }

    fn look_up(&mut self, degrees: f32) {
        self.ui.pitch = (self.ui.pitch + degrees).clamp(-MAX_PITCH, MAX_PITCH);
    }

    fn attack(&mut self) {
        let is_ready = self
            .controls
            .last_attack
            .is_none_or(|last| self.now.saturating_sub(last) >= ATTACK_COOLDOWN_US);
        if self.situation.weapon.is_some() && is_ready {
            self.controls.last_attack = Some(self.now);
            self.actions.push(Action::Attack);
        }
    }

    fn pick_up(&mut self, slot: usize) {
        if let Some(item) = self.situation.in_strip(slot) {
            self.actions.push(Action::PickUp(item));
        }
    }

    fn open_menu(&mut self, highlight: bool) {
        self.ui.open_menu();
        self.actions.push(Action::MenuOpened { highlight });
        self.drop_stale();
    }

    fn switch_inventory(&mut self, on: bool) {
        self.ui.inventory = on;
        self.cancel_items();
        self.switched(Switch::Inventory, on);
    }

    fn open_talk(&mut self, keyboard: bool) {
        self.cancel_items();
        self.ui.talk = true;
        self.ui.talk_empty = true;
        self.ui.keyboard = keyboard;
        self.switched(Switch::Talk, true);
    }

    fn close_talk(&mut self) {
        self.ui.talk = false;
        self.ui.talk_empty = true;
        self.close_keyboard();
        self.switched(Switch::Talk, false);
    }

    fn close_keyboard(&mut self) {
        self.ui.keyboard = false;
        self.keyboard.pressed.clear();
        self.stop_typing();
        for contact in &mut self.controls.contacts {
            if matches!(contact.role, Role::KeyCap(_)) {
                contact.role = Role::Dead;
            }
        }
    }

    fn send_talk(&mut self) {
        if !self.ui.talk_empty {
            self.ui.talk_empty = true;
            self.actions.push(Action::SendTalk);
        }
    }

    fn type_char(&mut self, char: u8) {
        if !matches!(char, 8 | 127) {
            self.ui.talk_empty = false;
        }
        self.actions.push(Action::Type(char));
    }

    /// Ends the repetition of a key of the on-screen keyboard.
    fn stop_typing(&mut self) {
        self.controls.type_repeat = None;
    }

    fn cancel_items(&mut self) {
        self.controls.pad_holds_item = false;
        for contact in &mut self.controls.contacts {
            if matches!(contact.role, Role::Row(_)) {
                contact.role = Role::Dead;
            }
        }
    }

    /// Forgets everything that is held, as when the window loses the focus.
    pub fn clear(&mut self) {
        let old = std::mem::take(self.controls);
        *self.controls = Controls {
            unfocused: old.unfocused,
            last_attack: old.last_attack,
            last_auto_pickup: old.last_auto_pickup,
            last_update: old.last_update,
            ..Default::default()
        };
        self.keyboard.pressed.clear();
        self.keyboard.keys.clear();
        self.intent.jump = false;
        self.ui.pickup_highlight = None;
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            self.clear();
        }
        self.controls.unfocused = !focused;
    }

    // --- Mouse and fingers ---

    pub fn mouse_button(&mut self, button: MouseButton, down: bool, position: [i32; 2]) {
        if self.ui.layer() != Layer::World {
            if button == MouseButton::Left {
                let phase = if down { Phase::Begin } else { Phase::End };
                self.screen_pointer(MOUSE, phase, position);
            }
            return;
        }
        if !matches!(button, MouseButton::Left | MouseButton::Right) {
            return;
        }
        let mouse = self.controls.contacts[MOUSE];
        if !down {
            self.controls.mouse_buttons.remove(&button);
            if mouse.button == Some(button) {
                self.end_contact(MOUSE, position);
            }
            return;
        }
        if self.controls.mouse_buttons.is_empty() {
            self.start_contact(MOUSE, position, button);
        } else if button == MouseButton::Left {
            if matches!(mouse.role, Role::Drag { .. } | Role::Turn { .. }) {
                self.attack();
            }
        } else {
            if mouse.role == Role::Walk {
                self.intent.jump = true;
            }
            self.move_contact(MOUSE, position);
        }
        if self.ui.layer() == Layer::World {
            self.controls.mouse_buttons.insert(button);
        }
    }

    pub fn mouse_moved(&mut self, position: [i32; 2]) {
        if self.ui.layer() != Layer::World {
            self.screen_pointer(MOUSE, Phase::Move, position);
        } else if self.controls.contacts[MOUSE].button.is_some() {
            self.move_contact(MOUSE, position);
        }
    }

    pub fn mouse_wheel(&mut self, up: bool) {
        // In the world it did nothing but scroll the old inventory.
        if self.ui.layer() != Layer::World {
            self.screen(ScreenInput::Wheel(if up { 1 } else { -1 }));
        }
    }

    /// Movement of a captured mouse in first person.
    pub fn mouse_look(&mut self, [x, y]: [f32; 2]) {
        self.controls.look_yaw += x * LOOK_SPEED;
        self.look_up(-y * LOOK_SPEED);
    }

    /// `finger` is 1 to 3.
    pub fn touch(&mut self, finger: usize, phase: Phase, position: [i32; 2]) {
        self.ui.has_touch = true;
        if self.ui.layer() != Layer::World {
            self.screen_pointer(finger, phase, position);
            return;
        }
        match phase {
            Phase::Begin => self.start_contact(finger, position, MouseButton::Left),
            Phase::Move if self.controls.contacts[finger].button.is_some() => {
                self.move_contact(finger, position);
            }
            Phase::Move => {}
            Phase::End => self.end_contact(finger, position),
            Phase::Cancel => {
                self.lift_cap(finger);
                self.controls.contacts[finger] = Contact::default();
            }
        }
    }

    fn screen_pointer(&mut self, id: usize, phase: Phase, position: [i32; 2]) {
        let cell = self.screen.cell(position);
        self.screen(ScreenInput::Pointer { id, phase, cell });
    }

    fn start_contact(&mut self, id: usize, position: [i32; 2], button: MouseButton) {
        self.lift_cap(id);
        self.controls.contacts[id] = Contact::default();
        let role = self.role_of(id, self.screen.cell(position), button == MouseButton::Left);
        if self.ui.layer() == Layer::World {
            self.controls.contacts[id] = Contact {
                role,
                from: position,
                position,
                button: Some(button),
            };
        }
    }

    /// Decides what a new contact does, the first match wins. Some of it is done at once.
    fn role_of(&mut self, id: usize, cell: [i32; 2], is_left: bool) -> Role {
        let [columns, rows] = self.screen.cells;
        let [x, y] = cell;
        if is_left && y >= rows - BAR_HEIGHT {
            if x >= columns - BAR_WIDTH {
                self.open_menu(false);
                return Role::Dead;
            }
            if x < BAR_WIDTH {
                self.switch_inventory(!self.ui.inventory);
                return Role::Dead;
            }
        }
        let areas = self.areas;
        if self.ui.inventory && !self.ui.talk {
            let row = areas.hit(cell, |target| matches!(target, UiTarget::InventoryRow(_)));
            if let Some(UiTarget::InventoryRow(row)) = row {
                self.actions.push(Action::SelectRow(row));
                if is_left {
                    return Role::Row(row);
                }
                self.actions.push(Action::DropFocused);
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::InventoryPanel) {
                return Role::Dead;
            }
            // Another finger lets go of the item.
            if id != MOUSE {
                for contact in &mut self.controls.contacts[1..] {
                    if matches!(contact.role, Role::Row(_)) {
                        contact.role = Role::Dead;
                        return Role::Dead;
                    }
                }
            }
        }
        if is_left {
            let slot = areas.hit(cell, |target| matches!(target, UiTarget::PickupSlot(_)));
            if let Some(UiTarget::PickupSlot(slot)) = slot {
                if !self.any_contact(|role| matches!(role, Role::Row(_))) {
                    self.pick_up(slot);
                }
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::PickupStrip) {
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::PlaceButton) {
                self.actions.push(Action::PlaceHeld);
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::TakeButton) {
                if let Some((block, _)) = self.situation.block_in_reach {
                    self.actions.push(Action::PickUp(block));
                }
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::SkiButton) {
                self.toggle_skis();
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::MinimapTab) {
                self.show_minimap(true);
                return Role::Dead;
            }
            if self.is_on(cell, UiTarget::HeldPreview) && self.situation.placeable {
                self.actions.push(Action::PlaceHeld);
                return Role::Dead;
            }
        }
        if self.ui.keyboard {
            let cap = areas.hit(cell, |target| matches!(target, UiTarget::KeyCap { .. }));
            if let Some(UiTarget::KeyCap { row, column }) = cap {
                return self.press_cap(id, row, column, is_left);
            }
        }
        if x < areas.scene_shift && areas.beside_panel(y) {
            return Role::Dead;
        }
        let is_turning = |role| matches!(role, Role::Drag { .. } | Role::Turn { .. });
        if !is_left {
            return if self.any_contact(is_turning) {
                Role::Dead
            } else {
                Role::Drag {
                    start_yaw: self.intent.yaw,
                }
            };
        }
        if self.is_on(cell, UiTarget::Character) {
            return Role::Character;
        }
        // A horizontal drag hides the map, including touchpads and browsers sending mouse events.
        if self.is_on(cell, UiTarget::Minimap) {
            return Role::Minimap;
        }
        if !is_turning(self.controls.contacts[MOUSE].role) {
            if x > areas.scene_shift && x < areas.scene_shift + TURN_WIDTH {
                return Role::Turn { side: -1 };
            }
            if x >= columns - TURN_WIDTH {
                return Role::Turn { side: 1 };
            }
        }
        if self.any_contact(|role| role == Role::Walk) {
            self.intent.jump = true;
            return Role::Dead;
        }
        Role::Walk
    }

    fn any_contact(&self, wanted: impl Fn(Role) -> bool) -> bool {
        self.controls
            .contacts
            .iter()
            .any(|contact| wanted(contact.role))
    }

    fn is_on(&self, cell: [i32; 2], wanted: UiTarget) -> bool {
        self.areas.hit(cell, |target| target == wanted).is_some()
    }

    fn press_cap(&mut self, id: usize, row: usize, column: usize, is_left: bool) -> Role {
        let cap = self.keyboard.cap(row, column);
        let mut char = self.keyboard.press(cap);
        if !is_left || self.any_contact(|role| role == Role::KeyCap(cap)) {
            return Role::Dead;
        }
        // The mouse cannot hold Shift and press another key.
        if cap == Cap::LeftShift && id == MOUSE && self.keyboard.pressed.remove(&cap) {
            char = None;
        } else {
            if char == Some(b'\n') && !self.keyboard.shift().contains(&true) {
                self.send_talk();
                char = None;
            }
            if let Some(char) = char {
                self.type_char(char);
            }
            self.keyboard.pressed.insert(cap);
        }
        self.controls.type_repeat = Some(TypeRepeat {
            cap,
            char,
            since: self.now,
        });
        Role::KeyCap(cap)
    }

    /// Ends the press of a key of the on-screen keyboard, if the contact is one.
    fn lift_cap(&mut self, id: usize) {
        let contact = &mut self.controls.contacts[id];
        let Role::KeyCap(cap) = contact.role else {
            return;
        };
        contact.role = Role::Dead;
        if cap != Cap::LeftShift || id != MOUSE {
            self.keyboard.pressed.remove(&cap);
        }
        if self
            .controls
            .type_repeat
            .is_some_and(|repeat| repeat.cap == cap)
        {
            self.stop_typing();
        }
    }

    fn move_contact(&mut self, id: usize, position: [i32; 2]) {
        let contact = &mut self.controls.contacts[id];
        contact.position = position;
        let contact = *contact;
        let cell = self.screen.cell(position);
        match contact.role {
            Role::Character
                if !self.is_near_start(contact, position)
                    || !self.is_on(cell, UiTarget::Character) =>
            {
                let role = if self.any_contact(|role| role == Role::Walk) {
                    Role::Dead
                } else {
                    Role::Walk
                };
                self.controls.contacts[id].role = role;
            }
            Role::Minimap => self.wipe_minimap(id),
            Role::KeyCap(cap) => {
                let target = self
                    .areas
                    .hit(cell, |target| matches!(target, UiTarget::KeyCap { .. }));
                let is_same = matches!(target, Some(UiTarget::KeyCap { row, column })
                    if self.keyboard.cap(row, column) == cap);
                if !is_same {
                    self.lift_cap(id);
                }
            }
            _ => {}
        }
    }

    /// A finger that goes to the side takes the minimap away and does nothing else until it is
    /// lifted. One that goes up or down walks.
    fn wipe_minimap(&mut self, id: usize) {
        let Contact { from, position, .. } = self.controls.contacts[id];
        let [x, y] = [0, 1].map(|i| (position[i] - from[i]).abs());
        let font = self.screen.font;
        let role = if x >= WIPE * font[0] && x > y {
            self.show_minimap(false);
            Role::Dead
        } else if y < WALK * font[1] || x > y {
            return;
        } else if self.any_contact(|role| role == Role::Walk) {
            Role::Dead
        } else {
            Role::Walk
        };
        self.controls.contacts[id].role = role;
    }

    /// Whether the contact has moved by one cell at most.
    fn is_near_start(&self, contact: Contact, position: [i32; 2]) -> bool {
        let from = self.screen.cell(contact.from);
        let to = self.screen.cell(position);
        (to[0] - from[0]).abs() <= 1 && (to[1] - from[1]).abs() <= 1
    }

    fn end_contact(&mut self, id: usize, position: [i32; 2]) {
        self.lift_cap(id);
        // A quick one may not have been seen on its way.
        if self.controls.contacts[id].role == Role::Minimap {
            self.move_contact(id, position);
        }
        let contact = std::mem::take(&mut self.controls.contacts[id]);
        match contact.role {
            Role::Row(row) => {
                self.actions.push(Action::SelectRow(row));
                self.actions.push(Action::UseFocused);
            }
            Role::Character if self.is_near_start(contact, position) => self.tap_character(),
            _ => {}
        }
    }

    fn tap_character(&mut self) {
        let is_double = self
            .controls
            .last_tap
            .is_some_and(|last| self.now.saturating_sub(last) <= DOUBLE_TAP_US);
        self.controls.last_tap = Some(self.now);
        if is_double && self.situation.placeable {
            self.actions.push(Action::PlaceHeld);
            if self.ui.talk {
                self.close_talk();
            }
        } else if self.ui.talk {
            self.close_talk();
        } else {
            self.open_talk(true);
        }
    }

    // --- Gamepad ---

    pub fn pad_mounted(&mut self, connected: bool) {
        self.controls.pad_pressed = Default::default();
        self.controls.pad_repeat = None;
        self.controls.pad_holds_item = false;
        self.ui.pickup_highlight = None;
        if self.ui.layer() != Layer::World {
            self.screen(ScreenInput::PadMounted(connected));
        }
        self.follow_stick(None);
    }

    /// Takes an output of the gamepad mapping that has changed.
    pub fn pad_output(&mut self, output: PadOutput) {
        if self.controls.unfocused {
            return;
        }
        match output {
            PadOutput::Axis(..) => self.follow_stick(Some(output)),
            PadOutput::Button(button, value) => {
                let down = value >= PRESSED;
                if self.controls.pad_pressed[button] != down {
                    self.pad_button(button, down);
                }
            }
        }
    }

    fn follow_stick(&mut self, moved: Option<PadOutput>) {
        if self.ui.layer() == Layer::World {
            let stick = self
                .pad
                .map_or([0; 2], |pad| [0, 1].map(|axis| pad.axis_output(axis)));
            let typing =
                self.ui.keyboard && (self.controls.pad_pressed[0] || self.controls.pad_pressed[1]);
            self.keyboard.follow_stick(stick, typing, moved);
        }
    }

    fn pad_button(&mut self, button: usize, down: bool) {
        self.controls.pad_pressed[button] = down;
        let repeats = (11..=14).contains(&button) || button == 2 && self.ui.talk;
        if !down {
            self.controls.pad_repeat = None;
        } else if repeats {
            self.controls.pad_repeat = Some(PadRepeat {
                button,
                since: self.now,
            });
        }
        if self.ui.layer() != Layer::World {
            self.screen(ScreenInput::PadButton { button, down });
            return;
        }
        match (down, self.ui.talk) {
            (true, false) => self.press_pad_in_world(button),
            (true, true) => self.press_pad_while_talking(button),
            (false, _) => self.release_pad(button),
        }
        self.follow_stick(None);
    }

    fn press_pad_in_world(&mut self, button: usize) {
        match button {
            0 => self.attack(),
            1 => self.intent.jump = true,
            2 => self.controls.pad_holds_item = self.ui.inventory,
            3 if self.situation.in_strip(0).is_some() => self.ui.pickup_highlight = Some(0),
            6 => self.open_menu(true),
            9 => self.switch_inventory(!self.ui.inventory),
            10 => self.open_talk(true),
            11 => self.move_focus(-1),
            12 => self.move_focus(1),
            13 => match self.ui.pickup_highlight {
                Some(slot) if slot > 0 => self.ui.pickup_highlight = Some(slot - 1),
                _ => self.move_focus(-1),
            },
            14 => match self.ui.pickup_highlight {
                Some(slot) if self.situation.in_strip(slot + 1).is_some() => {
                    self.ui.pickup_highlight = Some(slot + 1);
                }
                _ => self.move_focus(1),
            },
            _ => {}
        }
    }

    fn move_focus(&mut self, rows: i32) {
        if self.ui.inventory && !self.controls.pad_holds_item {
            self.actions.push(Action::MoveFocus(rows));
        }
    }

    fn press_pad_while_talking(&mut self, button: usize) {
        match button {
            2 => self.type_char(8),
            3 => self.send_talk(),
            6 => self.open_menu(true),
            9 => self.switch_inventory(!self.ui.inventory),
            10 => self.close_talk(),
            11 => self.actions.push(Action::Cursor(Cursor::Up)),
            12 => self.actions.push(Action::Cursor(Cursor::Down)),
            13 => self.actions.push(Action::Cursor(Cursor::Left)),
            14 => self.actions.push(Action::Cursor(Cursor::Right)),
            _ => {}
        }
    }

    fn release_pad(&mut self, button: usize) {
        match button {
            0 | 1 if self.ui.keyboard => {
                if let Some(char) = self.keyboard.pad_char(button == 1) {
                    self.type_char(char);
                }
            }
            2 if std::mem::take(&mut self.controls.pad_holds_item) => {
                self.actions.push(Action::UseFocused);
            }
            3 => {
                if let Some(slot) = self.ui.pickup_highlight.take() {
                    self.pick_up(slot);
                }
            }
            _ => {}
        }
    }

    // --- Once per frame ---

    /// Repeats what is held, attacks and picks up by itself and renews the intent. Call
    /// it after the events of the frame.
    pub fn update(&mut self) {
        self.drop_stale();
        self.repeat_pad();
        self.repeat_typing();
        self.ui.player_list = self.ui.layer() == Layer::World && self.is_held(KeyCode::Tab);
        self.ui.pickup_highlight = match (self.ui.pickup_highlight, self.situation.strip_len) {
            (Some(slot), 1..) => Some(slot.min(self.situation.strip_len - 1)),
            _ => None,
        };
        self.move_player();
        self.pick_up_automatically();
        self.attack_automatically();
    }

    /// Ends what does not fit any more to what is open.
    fn drop_stale(&mut self) {
        if self.ui.layer() != Layer::World {
            for id in 0..CONTACTS {
                self.lift_cap(id);
            }
            self.controls.contacts = Default::default();
            self.controls.mouse_buttons.clear();
        }
        if !self.ui.talk {
            self.ui.keyboard = false;
        }
        if !self.ui.keyboard {
            self.close_keyboard();
        }
        if !self.ui.inventory || self.ui.layer() != Layer::World {
            self.cancel_items();
        }
    }

    fn repeat_pad(&mut self) {
        let Some(repeat) = self.controls.pad_repeat else {
            return;
        };
        if repeat.button == 2 && !self.ui.talk {
            self.controls.pad_repeat = None;
        } else if self.now.saturating_sub(repeat.since) > REPEAT_DELAY_US {
            self.pad_button(repeat.button, true);
            self.controls.pad_repeat = Some(PadRepeat {
                since: self.now - REPEAT_DELAY_US + PAD_REPEAT_US,
                ..repeat
            });
        }
    }

    fn repeat_typing(&mut self) {
        let Some(mut repeat) = self.controls.type_repeat else {
            return;
        };
        let Some(char) = repeat.char else {
            return;
        };
        while self.now.saturating_sub(repeat.since) >= REPEAT_DELAY_US {
            self.type_char(char);
            repeat.since += TYPE_REPEAT_US;
        }
        self.controls.type_repeat = Some(repeat);
    }

    fn pick_up_automatically(&mut self) {
        if !self.settings.auto_pickup || self.ui.layer() != Layer::World || self.ui.talk {
            return;
        }
        let mut pickups = self.situation.pickups.iter();
        let Some(pickup) = pickups.find(|pickup| !pickup.explicit_only) else {
            return;
        };
        let is_ready = self
            .controls
            .last_auto_pickup
            .is_none_or(|last| self.now.saturating_sub(last) >= PICKUP_COOLDOWN_US);
        if is_ready {
            self.controls.last_auto_pickup = Some(self.now);
            self.actions.push(Action::PickUp(pickup.item));
        }
    }

    fn attack_automatically(&mut self) {
        let is_busy = self.ui.main_menu || self.ui.menu || self.ui.talk;
        if !is_busy && self.settings.auto_attack && self.situation.target_in_reach {
            self.attack();
        }
    }
}

fn is_modifier(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

/// The character a key press types: 32 to 126, 8 for Backspace, 127 for Delete or a
/// new line.
fn typed_char(event: &KeyEvent) -> Option<u8> {
    match event.key {
        KeyCode::Backspace => Some(8),
        KeyCode::Delete => Some(127),
        KeyCode::Enter | KeyCode::NumpadEnter => Some(b'\n'),
        _ => {
            let char = *event.text?.as_bytes().first()?;
            (32..127).contains(&char).then_some(char)
        }
    }
}
