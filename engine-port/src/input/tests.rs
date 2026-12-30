use bevy::ecs::system::RunSystemOnce;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseMotion};
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorMoved, CursorOptions, WindowEvent, WindowFocused};

use super::action::*;
use super::controls::{Contact, Controls, Input, KeyEvent, Role, Screen};
use super::keyboard::OnScreenKeyboard;
use super::mapping::{AXES, BUTTONS, DEVICE_BUTTONS, Mapping, PadOutput, standard_mapping};
use super::state::*;
use crate::window::CellLayout;

const FRAME_US: u64 = 16_000;
const MOUSE: usize = 0;
const FINGER: usize = 1;

/// Everything `Input` works on, with a window of 100 x 60 cells of 10 x 16 pixels.
struct Game {
    controls: Controls,
    ui: UiState,
    keyboard: OnScreenKeyboard,
    pad: Mapping,
    intent: Intent,
    situation: Situation,
    settings: InputSettings,
    areas: UiAreas,
    now: u64,
    actions: Vec<Action>,
}

impl Game {
    fn new() -> Self {
        Self {
            controls: Controls::default(),
            ui: UiState::default(),
            keyboard: OnScreenKeyboard::default(),
            pad: Mapping::new(AXES, DEVICE_BUTTONS, standard_mapping()),
            intent: Intent::default(),
            situation: Situation::default(),
            settings: InputSettings {
                auto_attack: false,
                auto_pickup: false,
            },
            areas: UiAreas::default(),
            now: 1_000_000,
            actions: Vec::new(),
        }
    }

    fn input(&mut self) -> Input<'_> {
        Input {
            controls: &mut self.controls,
            ui: &mut self.ui,
            keyboard: &mut self.keyboard,
            pad: Some(&self.pad),
            intent: &mut self.intent,
            situation: &self.situation,
            settings: self.settings,
            areas: &self.areas,
            screen: Screen {
                size: [1000, 960],
                cells: [100, 60],
                font: [10, 16],
                origin: [0, 0],
            },
            now: self.now,
            actions: &mut self.actions,
        }
    }

    fn event(&mut self, key: KeyCode, down: bool, repeat: bool, text: Option<&str>) {
        self.input().key(KeyEvent {
            key,
            down,
            repeat,
            text,
        });
    }

    fn press(&mut self, key: KeyCode) {
        self.event(key, true, false, None);
    }

    fn release(&mut self, key: KeyCode) {
        self.event(key, false, false, None);
    }

    /// Presses and releases a key that types something.
    fn type_text(&mut self, key: KeyCode, text: &str) {
        self.event(key, true, false, Some(text));
        self.release(key);
    }

    fn frame(&mut self) {
        self.now += FRAME_US;
        self.input().update();
    }

    fn wait(&mut self, us: u64) {
        for _ in 0..us.div_ceil(FRAME_US) {
            self.frame();
        }
    }

    fn pad_axis(&mut self, axis: usize, value: i16) {
        for output in self.pad.set_axis(axis, value) {
            self.input().pad_output(output);
        }
    }

    fn pad_button(&mut self, button: usize, down: bool) {
        for output in self.pad.set_button(button, if down { 32767 } else { 0 }) {
            self.input().pad_output(output);
        }
    }

    fn take(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }
}

/// Middle of a cell in pixels.
fn pixel([x, y]: [i32; 2]) -> [i32; 2] {
    [x * 10 + 5, (59 - y) * 16 + 8]
}

const MIDDLE: [i32; 2] = [50, 30];

fn sent(force: f32) -> f32 {
    (force * 127.0).round() / 127.0
}

// --- Keyboard ---

#[test]
fn keys_walk_with_equal_speed_in_all_directions() {
    let mut game = Game::new();
    game.press(KeyCode::KeyW);
    game.frame();
    assert_eq!(game.intent.force, [0.0, 1.0, 0.0]);
    game.press(KeyCode::ArrowRight);
    game.frame();
    let diagonal = sent(0.5f32.sqrt());
    assert_eq!(game.intent.force, [diagonal, diagonal, 0.0]);
    game.press(KeyCode::KeyS);
    game.press(KeyCode::ShiftLeft);
    game.frame();
    assert_eq!(game.intent.force, [sent(0.5), 0.0, 0.0]);
    for key in [KeyCode::KeyW, KeyCode::ArrowRight, KeyCode::KeyS] {
        game.release(key);
    }
    game.frame();
    assert_eq!(game.intent.force, [0.0; 3]);
}

#[test]
fn turn_keys_turn_by_180_degrees_per_second() {
    for (key, sign) in [
        (KeyCode::KeyQ, -1.0),
        (KeyCode::KeyE, 1.0),
        (KeyCode::F1, -1.0),
        (KeyCode::F2, 1.0),
        (KeyCode::PageUp, -1.0),
        (KeyCode::PageDown, 1.0),
        (KeyCode::Delete, -1.0),
        (KeyCode::Insert, 1.0),
    ] {
        let mut game = Game::new();
        game.frame();
        game.press(key);
        game.wait(25 * FRAME_US);
        let yaw = game.intent.yaw;
        assert!((yaw - sign * 180.0 * 0.4).abs() < 0.2, "{key:?}: {yaw}");
    }
}

#[test]
fn yaw_stays_within_half_a_turn() {
    let mut game = Game::new();
    game.intent.yaw = 179.0;
    game.frame();
    game.press(KeyCode::KeyE);
    game.frame();
    assert!(
        (game.intent.yaw + 178.12).abs() < 0.011,
        "{}",
        game.intent.yaw
    );
}

#[test]
fn keys_of_the_world_have_their_actions() {
    let cases: [(KeyCode, &str, Action); 9] = [
        (KeyCode::KeyJ, "j", Action::Switched(Switch::Ski, true)),
        (KeyCode::KeyK, "k", Action::NextSkin),
        (KeyCode::F3, "", Action::NextWeather),
        (KeyCode::Backquote, "`", Action::NextWeather),
        (KeyCode::F5, "", Action::Say(0)),
        (KeyCode::F8, "", Action::Say(3)),
        (KeyCode::F10, "", Action::Screenshot),
        (KeyCode::F11, "", Action::FullScreen),
        (KeyCode::KeyM, "m", Action::Switched(Switch::Minimap, false)),
    ];
    for (key, text, action) in cases {
        let mut game = Game::new();
        game.type_text(key, text);
        assert_eq!(game.actions, [action], "{key:?}");
    }
}

#[test]
fn a_held_key_acts_once() {
    let mut game = Game::new();
    game.event(KeyCode::KeyK, true, false, Some("k"));
    game.event(KeyCode::KeyK, true, true, Some("k"));
    assert_eq!(game.actions, [Action::NextSkin]);
}

#[test]
fn brackets_move_the_placement_by_one_step() {
    let mut game = Game::new();
    game.event(KeyCode::BracketRight, true, false, Some("]"));
    game.event(KeyCode::BracketRight, true, true, Some("]"));
    game.type_text(KeyCode::BracketLeft, "[");
    assert_eq!(game.actions, [1, 1, -1].map(Action::PlacementHeight));
}

#[test]
fn keys_for_debugging_do_nothing_here() {
    let mut game = Game::new();
    game.press(KeyCode::ControlLeft);
    game.press(KeyCode::AltLeft);
    game.press(KeyCode::F9);
    game.type_text(KeyCode::BracketLeft, "[");
    assert_eq!(game.actions, []);
    assert!(!game.ui.clean_view);
}

#[test]
fn space_jumps_until_somebody_takes_the_jump() {
    let mut game = Game::new();
    game.type_text(KeyCode::Space, " ");
    game.frame();
    assert!(game.intent.take_jump());
    game.frame();
    assert!(!game.intent.jump);
}

#[test]
fn r_attacks_only_with_a_weapon() {
    let mut game = Game::new();
    game.type_text(KeyCode::KeyR, "r");
    assert_eq!(game.actions, []);
    game.situation.weapon = Some(7);
    game.type_text(KeyCode::Enter, "\r");
    assert_eq!(game.actions, []);
    game.type_text(KeyCode::KeyR, "r");
    assert_eq!(game.actions, [Action::Attack]);
}

#[test]
fn an_attack_during_the_cooldown_is_dropped() {
    let mut game = Game::new();
    game.situation.weapon = Some(7);
    game.type_text(KeyCode::KeyR, "r");
    game.type_text(KeyCode::KeyR, "r");
    assert_eq!(game.take(), [Action::Attack]);
    game.wait(500_000);
    game.frame();
    assert_eq!(game.take(), []);
    game.type_text(KeyCode::KeyR, "r");
    assert_eq!(game.take(), [Action::Attack]);
}

#[test]
fn the_weapon_swings_by_itself_only_at_somebody_in_reach() {
    let mut game = Game::new();
    game.settings.auto_attack = true;
    game.situation.weapon = Some(7);
    game.frame();
    assert_eq!(game.take(), []);
    // So the player never waits for a swing at nobody.
    game.type_text(KeyCode::KeyR, "r");
    assert_eq!(game.take(), [Action::Attack]);
    game.situation.target_in_reach = true;
    game.wait(500_000);
    game.frame();
    game.frame();
    assert_eq!(game.take(), [Action::Attack]);
    game.situation.target_in_reach = false;
    game.wait(500_000);
    game.frame();
    assert_eq!(game.actions, []);
}

#[test]
fn digits_pick_up_from_the_strip() {
    let mut game = Game::new();
    game.situation.pickups = [10, 11, 12]
        .map(|item| Pickup {
            item,
            explicit_only: false,
        })
        .to_vec();
    game.situation.strip_len = 2;
    game.type_text(KeyCode::Digit2, "2");
    game.type_text(KeyCode::Digit3, "3");
    assert_eq!(game.actions, [Action::PickUp(11)]);
}

#[test]
fn an_open_inventory_takes_the_arrow_keys_but_not_the_letters() {
    let mut game = Game::new();
    game.type_text(KeyCode::KeyI, "i");
    assert!(game.ui.inventory);
    game.take();
    game.press(KeyCode::ArrowDown);
    game.press(KeyCode::KeyD);
    game.frame();
    assert_eq!(game.take(), [Action::MoveFocus(1)]);
    assert_eq!(game.intent.force, [1.0, 0.0, 0.0]);
    game.type_text(KeyCode::KeyU, "u");
    game.type_text(KeyCode::KeyP, "p");
    game.type_text(KeyCode::Digit0, "0");
    assert_eq!(
        game.actions,
        [
            Action::UseFocused,
            Action::PlaceFocused,
            Action::DropFocused
        ]
    );
}

#[test]
fn talking_takes_all_letters() {
    let mut game = Game::new();
    game.press(KeyCode::Tab);
    game.frame();
    assert!(game.ui.talk && game.ui.player_list);
    game.release(KeyCode::Tab);
    game.take();
    game.type_text(KeyCode::KeyW, "w");
    game.type_text(KeyCode::Backquote, "`");
    game.type_text(KeyCode::Backspace, "\u{8}");
    game.press(KeyCode::KeyW);
    game.frame();
    assert_eq!(game.intent.force, [0.0; 3]);
    assert_eq!(game.take(), [b'w', b'`', 8].map(Action::Type));
    game.press(KeyCode::Home);
    game.press(KeyCode::F6);
    game.press(KeyCode::ShiftRight);
    game.press(KeyCode::F6);
    game.press(KeyCode::Tab);
    assert_eq!(
        game.take(),
        [
            Action::Cursor(Cursor::LineStart),
            Action::StorePhrase(1),
            Action::RecallPhrase(1),
            Action::SendTalk
        ]
    );
    game.press(KeyCode::Escape);
    assert!(!game.ui.talk);
}

#[test]
fn first_person_looks_around_with_keys_and_mouse() {
    let mut game = Game::new();
    game.type_text(KeyCode::KeyV, "v");
    game.frame();
    game.type_text(KeyCode::KeyL, "l");
    game.type_text(KeyCode::KeyT, "t");
    game.frame();
    assert_eq!((game.intent.yaw, game.ui.pitch), (5.0, 5.0));
    game.input().mouse_look([-20.0, 10.0]);
    game.frame();
    assert_eq!((game.intent.yaw, game.ui.pitch), (2.0, 3.5));
    game.input().mouse_look([0.0, -9999.0]);
    assert_eq!(game.ui.pitch, 85.0);
    game.press(KeyCode::F4);
    assert_eq!((game.ui.first_person, game.ui.pitch), (false, 0.0));
}

#[test]
fn open_screens_get_all_input() {
    let mut game = Game::new();
    game.type_text(KeyCode::Backslash, "\\");
    assert_eq!(game.ui.layer(), Layer::Menu);
    assert_eq!(game.take(), [Action::MenuOpened { highlight: true }]);
    game.press(KeyCode::ArrowDown);
    game.event(KeyCode::ArrowDown, true, true, None);
    game.event(KeyCode::KeyK, true, false, Some("k"));
    game.input()
        .mouse_button(MouseButton::Left, true, pixel([3, 4]));
    game.input().mouse_wheel(true);
    game.pad_button(0, true);
    let expected = [
        ScreenInput::Key(ScreenKey::Down),
        ScreenInput::Char(b'k'),
        ScreenInput::Pointer {
            id: 0,
            phase: Phase::Begin,
            cell: [3, 4],
        },
        ScreenInput::Wheel(1),
        ScreenInput::PadButton {
            button: 0,
            down: true,
        },
    ];
    assert_eq!(game.actions, expected.map(Action::Screen));
}

// --- Mouse and fingers ---

#[test]
fn the_mouse_pulls_away_from_the_middle() {
    let mut game = Game::new();
    game.input()
        .mouse_button(MouseButton::Left, true, [600, 360]);
    game.frame();
    assert_eq!(game.intent.force, [sent(0.4), sent(0.5), 0.0]);
    game.input().mouse_moved([500, 100]);
    game.frame();
    assert_eq!(game.intent.force, [0.0, 1.0, 0.0]);
    game.input()
        .mouse_button(MouseButton::Left, false, [500, 100]);
    game.frame();
    assert_eq!(game.intent.force, [0.0; 3]);
}

#[test]
fn a_finger_walks_by_its_movement_and_a_second_one_jumps() {
    let mut game = Game::new();
    game.input().touch(FINGER, Phase::Begin, [500, 480]);
    game.frame();
    assert_eq!(game.intent.force, [0.0; 3]);
    game.input().touch(FINGER, Phase::Move, [600, 530]);
    game.frame();
    assert_eq!(game.intent.force, [sent(0.4), sent(-0.2), 0.0]);
    game.input().touch(2, Phase::Begin, [400, 480]);
    assert!(game.intent.jump);
    game.input().touch(FINGER, Phase::Cancel, [600, 530]);
    game.frame();
    assert_eq!(game.intent.force, [0.0; 3]);
}

#[test]
fn left_drag_on_the_map_dismisses_instead_of_steering() {
    for delta in [-140, 140] {
        let mut game = Game::new();
        game.areas.add(UiTarget::Minimap, 66, 0, 34, 20);
        let [x, y] = pixel([80, 8]);
        game.frame();
        game.input().mouse_button(MouseButton::Left, true, [x, y]);
        game.input().mouse_moved([x + delta, y]);
        game.wait(5 * FRAME_US);
        game.input()
            .mouse_button(MouseButton::Left, false, [x + delta, y]);
        game.frame();
        assert_eq!(game.take(), [Action::Switched(Switch::Minimap, false)]);
        assert_eq!((game.intent.force, game.intent.yaw), ([0.0; 3], 0.0));
        assert!(!game.intent.jump);
    }
}

#[test]
fn a_finger_wipes_the_minimap_to_either_side_and_nobody_moves() {
    // Three cells are 30 pixels here.
    for way in [30, -30] {
        for seen_on_its_way in [true, false] {
            let mut game = Game::new();
            // Its right part lies over the side that turns.
            game.areas.add(UiTarget::Minimap, 66, 0, 34, 20);
            let [x, y] = pixel([94, 8]);
            game.frame();
            game.input().touch(FINGER, Phase::Begin, [x, y]);
            game.wait(5 * FRAME_US);
            assert!(game.ui.minimap);
            if seen_on_its_way {
                game.input().touch(FINGER, Phase::Move, [x + way, y - 8]);
                game.wait(5 * FRAME_US);
                game.input()
                    .touch(FINGER, Phase::Move, [x + 5 * way, y - 90]);
                game.wait(5 * FRAME_US);
            }
            game.input()
                .touch(FINGER, Phase::End, [x + 5 * way, y - 90]);
            game.frame();
            assert!(!game.ui.minimap, "{way} {seen_on_its_way}");
            assert_eq!(game.take(), [Action::Switched(Switch::Minimap, false)]);
            assert_eq!((game.intent.force, game.intent.yaw), ([0.0; 3], 0.0));
            assert!(!game.intent.jump);

            game.areas.clear();
            game.areas.add(UiTarget::MinimapTab, 94, 2, 6, 5);
            game.input().touch(FINGER, Phase::Begin, pixel([97, 4]));
            game.frame();
            assert!(game.ui.minimap, "it comes back");
            assert_eq!(game.intent.yaw, 0.0);
        }
    }
}

#[test]
fn a_finger_that_goes_up_on_the_minimap_walks() {
    let mut game = Game::new();
    game.areas.add(UiTarget::Minimap, 66, 0, 34, 20);
    let [x, y] = pixel([80, 8]);
    game.input().touch(FINGER, Phase::Begin, [x, y]);
    game.input().touch(FINGER, Phase::Move, [x + 10, y - 100]);
    game.frame();
    assert!(game.ui.minimap);
    assert_eq!(game.intent.force, [sent(0.04), sent(0.4), 0.0]);
}

#[test]
fn buttons_for_fingers_place_and_take_blocks() {
    let mut game = Game::new();
    game.areas.add(UiTarget::PlaceButton, 1, 3, 11, 5);
    game.areas.add(UiTarget::TakeButton, 1, 9, 11, 5);
    game.situation.block_in_reach = Some((7, true));
    // They lie over the side that turns.
    game.input().touch(FINGER, Phase::Begin, pixel([5, 5]));
    game.wait(5 * FRAME_US);
    assert_eq!(game.take(), [Action::PlaceHeld]);
    game.input().touch(2, Phase::Begin, pixel([5, 11]));
    game.wait(5 * FRAME_US);
    assert_eq!(game.take(), [Action::PickUp(7)]);
    assert_eq!((game.intent.force, game.intent.yaw), ([0.0; 3], 0.0));
}

#[test]
fn a_key_and_a_button_put_skis_on_and_take_them_off() {
    let mut game = Game::new();
    game.areas.add(UiTarget::SkiButton, 1, 15, 11, 5);
    game.type_text(KeyCode::KeyJ, "j");
    assert!(game.intent.ski);
    game.input().touch(FINGER, Phase::Begin, pixel([5, 17]));
    game.wait(5 * FRAME_US);
    assert!(!game.intent.ski);
    assert_eq!((game.intent.force, game.intent.yaw), ([0.0; 3], 0.0));
    let switched = |on| Action::Switched(Switch::Ski, on);
    assert_eq!(game.take(), [switched(true), switched(false)]);
    game.situation.rides = true;
    game.type_text(KeyCode::KeyJ, "j");
    assert_eq!(game.take(), [], "of no use for riders");
    // While talking it is a letter.
    game.situation.rides = false;
    game.ui.talk = true;
    game.type_text(KeyCode::KeyJ, "j");
    assert_eq!(game.take(), [Action::Type(b'j')]);
}

#[test]
fn dragging_with_the_right_button_turns() {
    let mut game = Game::new();
    game.frame();
    game.input()
        .mouse_button(MouseButton::Right, true, pixel(MIDDLE));
    let [x, y] = pixel(MIDDLE);
    game.input().mouse_moved([x - 100, y]);
    game.wait(1_000_000);
    assert!((game.intent.yaw - 20.0).abs() < 0.05, "{}", game.intent.yaw);
    // The other button attacks meanwhile.
    game.situation.weapon = Some(1);
    game.input()
        .mouse_button(MouseButton::Left, true, pixel(MIDDLE));
    assert_eq!(game.actions, [Action::Attack]);
}

#[test]
fn the_sides_of_the_view_turn() {
    for (cell, sign) in [([3, 30], -1.0), ([96, 30], 1.0)] {
        let mut game = Game::new();
        game.frame();
        game.input()
            .mouse_button(MouseButton::Left, true, pixel(cell));
        game.wait(10 * FRAME_US);
        let yaw = game.intent.yaw;
        assert!((yaw - sign * 28.8).abs() < 0.06, "{yaw}");
        assert_eq!(game.intent.force, [0.0; 3]);
    }
}

#[test]
fn upper_corners_open_menu_and_inventory() {
    let mut game = Game::new();
    game.input()
        .mouse_button(MouseButton::Left, true, pixel([2, 57]));
    assert!(game.ui.inventory);
    let mut game = Game::new();
    game.input().touch(FINGER, Phase::Begin, pixel([97, 57]));
    assert_eq!(game.actions, [Action::MenuOpened { highlight: false }]);
}

#[test]
fn a_row_is_used_on_release_and_dropped_by_the_right_button() {
    let mut game = Game::new();
    game.ui.inventory = true;
    game.areas.add(UiTarget::InventoryPanel, 0, 10, 40, 30);
    game.areas.add(UiTarget::InventoryRow(2), 1, 20, 38, 3);
    let row = pixel([10, 21]);
    game.input().mouse_button(MouseButton::Left, true, row);
    assert_eq!(game.take(), [Action::SelectRow(2)]);
    game.input().mouse_button(MouseButton::Left, false, row);
    assert_eq!(game.take(), [Action::SelectRow(2), Action::UseFocused]);
    game.input().mouse_button(MouseButton::Right, true, row);
    assert_eq!(game.take(), [Action::SelectRow(2), Action::DropFocused]);
}

#[test]
fn the_pickup_strip_lies_over_the_world() {
    let mut game = Game::new();
    game.situation.pickups = vec![Pickup {
        item: 5,
        explicit_only: true,
    }];
    game.situation.strip_len = 1;
    game.areas.add(UiTarget::PickupStrip, 40, 0, 20, 8);
    game.areas.add(UiTarget::PickupSlot(0), 42, 2, 5, 4);
    game.input()
        .mouse_button(MouseButton::Left, true, pixel([43, 3]));
    game.frame();
    assert_eq!(game.actions, [Action::PickUp(5)]);
    assert_eq!(game.intent.force, [0.0; 3]);
}

#[test]
fn tapping_the_character_talks_and_a_double_tap_places() {
    let tap = |game: &mut Game| {
        game.input()
            .mouse_button(MouseButton::Left, true, pixel(MIDDLE));
        game.input()
            .mouse_button(MouseButton::Left, false, pixel(MIDDLE));
    };
    let mut game = Game::new();
    game.areas.add(UiTarget::Character, 47, 27, 7, 7);
    tap(&mut game);
    assert!(game.ui.talk && game.ui.keyboard);
    game.wait(1_000_000);
    tap(&mut game);
    assert!(!game.ui.talk && !game.ui.keyboard);

    game.wait(1_000_000);
    game.situation.placeable = true;
    game.take();
    tap(&mut game);
    tap(&mut game);
    assert!(game.actions.contains(&Action::PlaceHeld));
    assert!(!game.ui.talk);
}

#[test]
fn leaving_the_character_starts_to_walk() {
    let mut game = Game::new();
    game.areas.add(UiTarget::Character, 47, 27, 7, 7);
    game.input()
        .mouse_button(MouseButton::Left, true, pixel(MIDDLE));
    game.input().mouse_moved(pixel([80, 30]));
    game.frame();
    assert!(game.intent.force[0] > 0.9);
}

#[test]
fn caps_type_and_repeat() {
    let mut game = Game::new();
    game.ui.talk = true;
    game.ui.keyboard = true;
    game.areas
        .add(UiTarget::KeyCap { row: 0, column: 0 }, 10, 10, 4, 3);
    let cap = pixel([11, 11]);
    game.input().touch(FINGER, Phase::Begin, cap);
    assert_eq!(game.take(), [Action::Type(b'q')]);
    assert!(game.keyboard.lit(0, 0));
    game.wait(480_000);
    assert_eq!(game.take(), []);
    game.wait(300_000);
    let repeats = game.take().len();
    assert!((9..=11).contains(&repeats), "{repeats}");
    game.input().touch(FINGER, Phase::End, cap);
    game.wait(600_000);
    assert_eq!(game.take(), []);
    assert!(!game.keyboard.lit(0, 0));
}

// --- Gamepad ---

#[test]
fn the_left_stick_walks_and_the_triggers_turn_by_degrees() {
    let mut game = Game::new();
    game.frame();
    game.pad_axis(0, 16384);
    game.pad_axis(1, -32767);
    game.frame();
    assert_eq!(game.intent.force, [sent(0.5), sent(31.0 / 32.0), 0.0]);
    game.pad_axis(0, 0);
    game.pad_axis(1, 0);
    game.pad_axis(4, 16384);
    game.wait(25 * FRAME_US);
    assert_eq!(game.intent.force, [0.0; 3]);
    let yaw = game.intent.yaw;
    assert!((yaw - 36.0).abs() < 0.2, "{yaw}");
}

#[test]
fn pad_buttons_act_in_the_world() {
    let mut game = Game::new();
    game.situation.weapon = Some(1);
    game.pad_button(0, true);
    game.pad_button(1, true);
    assert_eq!(game.take(), [Action::Attack]);
    assert!(game.intent.jump);
    game.pad_button(9, true);
    game.take();
    game.pad_button(12, true);
    game.pad_button(12, false);
    game.pad_button(2, true);
    game.pad_button(2, false);
    assert_eq!(game.take(), [Action::MoveFocus(1), Action::UseFocused]);
}

#[test]
fn the_pad_chooses_from_the_strip() {
    let mut game = Game::new();
    game.situation.pickups = [10, 11]
        .map(|item| Pickup {
            item,
            explicit_only: false,
        })
        .to_vec();
    game.situation.strip_len = 2;
    game.pad_button(3, true);
    game.pad_button(14, true);
    game.pad_button(14, false);
    assert_eq!(game.ui.pickup_highlight, Some(1));
    game.pad_button(3, false);
    assert_eq!(game.actions, [Action::PickUp(11)]);
    assert_eq!(game.ui.pickup_highlight, None);
}

#[test]
fn the_directional_pad_repeats() {
    let mut game = Game::new();
    game.ui.inventory = true;
    game.pad_button(12, true);
    game.wait(480_000);
    assert_eq!(game.take(), [Action::MoveFocus(1)]);
    game.wait(300_000);
    let repeats = game.take().len();
    assert!((4..=6).contains(&repeats), "{repeats}");
    game.pad_button(12, false);
    game.wait(600_000);
    assert_eq!(game.take(), []);
}

#[test]
fn the_pad_types() {
    let mut game = Game::new();
    game.pad_button(10, true);
    assert!(game.ui.talk && game.ui.keyboard);
    game.take();
    // Left third, then the key in the middle of it.
    game.pad_axis(0, -32767);
    game.pad_button(0, true);
    game.pad_axis(0, 0);
    assert_eq!(game.keyboard.pad_cap(), Some((1, 1)));
    game.pad_button(0, false);
    game.pad_button(1, true);
    game.pad_button(1, false);
    game.pad_button(3, true);
    assert_eq!(
        game.actions[..],
        [Action::Type(b's'), Action::Type(b'G'), Action::SendTalk]
    );
}

// --- By itself ---

#[test]
fn attacks_and_picks_up_by_itself_if_wanted() {
    let mut game = Game::new();
    game.situation.weapon = Some(1);
    game.situation.target_in_reach = true;
    game.situation.pickups = vec![Pickup {
        item: 4,
        explicit_only: false,
    }];
    game.wait(1_000_000);
    assert_eq!(game.actions, []);
    game.settings = InputSettings::default();
    game.wait(1_600_000);
    let count = |wanted| {
        game.actions
            .iter()
            .filter(|&&action| action == wanted)
            .count()
    };
    assert_eq!(count(Action::Attack), 4);
    assert_eq!(count(Action::PickUp(4)), 4);
    game.situation.pickups[0].explicit_only = true;
    game.situation.pickups.push(Pickup {
        item: 5,
        explicit_only: false,
    });
    game.take();
    game.wait(400_000);
    assert!(game.actions.contains(&Action::PickUp(5)));
    assert!(!game.actions.contains(&Action::PickUp(4)));
    game.take();
    game.ui.talk = true;
    game.wait(1_000_000);
    assert_eq!(game.actions, []);
}

#[test]
fn losing_the_focus_lets_go_of_everything() {
    let mut game = Game::new();
    game.press(KeyCode::KeyW);
    game.press(KeyCode::KeyE);
    game.pad_button(12, true);
    game.input()
        .mouse_button(MouseButton::Left, true, pixel([70, 30]));
    game.input().focus(false);
    game.pad_axis(0, 32767);
    let yaw = game.intent.yaw;
    game.wait(700_000);
    assert_eq!(game.intent.force, [0.0; 3]);
    assert_eq!(game.intent.yaw, yaw);
    game.input().focus(true);
    game.frame();
    // The stick is still pushed.
    assert_eq!(game.intent.force, [sent(31.0 / 32.0), 0.0, 0.0]);
}

// --- Mapping ---

#[test]
fn a_mapping_turns_buttons_into_axes_and_back() {
    let mut bytes = standard_mapping();
    // The negative half of the first axis is button 3, buttons 0 and 1 are axis 1.
    bytes[0] = 0x80 | 3;
    bytes[2 * AXES] = 1;
    bytes[2 * AXES + 1] = 1 | 0x40;
    let mut pad = Mapping::new(AXES, DEVICE_BUTTONS, bytes);
    assert_eq!(pad.set_axis(0, -20000), [PadOutput::Button(3, 20000)]);
    assert_eq!(pad.set_button(0, 32767), [PadOutput::Axis(1, 32767)]);
    assert_eq!(pad.set_button(1, 32767), [PadOutput::Axis(1, 0)]);
}

// --- In the app ---

#[test]
fn window_events_become_the_intent() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, super::InputPlugin));
    let window = app.world_mut().spawn_empty().id();
    app.world_mut()
        .write_message(WindowEvent::KeyboardInput(KeyboardInput {
            key_code: KeyCode::KeyD,
            logical_key: Key::Character("d".into()),
            state: ButtonState::Pressed,
            text: Some("d".into()),
            repeat: false,
            window,
        }));
    app.update();
    assert_eq!(app.world().resource::<Intent>().force, [1.0, 0.0, 0.0]);
    app.world_mut()
        .write_message(WindowEvent::WindowFocused(WindowFocused {
            window,
            focused: false,
        }));
    app.update();
    assert_eq!(app.world().resource::<Intent>().force, [0.0; 3]);
    let actions = app
        .world_mut()
        .run_system_once(|mut actions: MessageReader<Action>| actions.read().count());
    assert_eq!(actions.unwrap(), 0);
}

#[test]
fn background_motion_and_key_repeats_do_not_move_the_player() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, super::InputPlugin));
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().resource_mut::<UiState>().first_person = true;
    let focus = |focused| WindowEvent::WindowFocused(WindowFocused { window, focused });
    let turn_and_walk = |app: &mut App| {
        app.world_mut()
            .write_message(WindowEvent::MouseMotion(MouseMotion {
                delta: Vec2::new(100.0, -20.0),
            }));
        app.world_mut()
            .write_message(WindowEvent::KeyboardInput(KeyboardInput {
                key_code: KeyCode::KeyD,
                logical_key: Key::Character("d".into()),
                state: ButtonState::Pressed,
                text: Some("d".into()),
                repeat: true,
                window,
            }));
    };
    let movement = |app: &App| {
        let intent = app.world().resource::<Intent>();
        let pitch = app.world().resource::<UiState>().pitch;
        (intent.yaw, pitch, intent.force)
    };
    app.world_mut().write_message(focus(false));
    turn_and_walk(&mut app);
    app.update();
    assert_eq!(movement(&app), (0.0, 0.0, [0.0; 3]));

    // The first repeat after switching back must work, even in the same frame.
    turn_and_walk(&mut app);
    app.world_mut().write_message(focus(true));
    turn_and_walk(&mut app);
    app.update();
    assert_eq!(movement(&app), (15.0, 3.0, [1.0, 0.0, 0.0]));
}

/// The game out of focus, after its window had 100 x 60 cells of 10 x 16 pixels.
fn unfocused_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, super::InputPlugin));
    app.insert_resource(Game::new().input().screen);
    let window = app.world_mut().spawn_empty().id();
    app.update();
    app.world_mut()
        .write_message(WindowEvent::WindowFocused(WindowFocused {
            window,
            focused: false,
        }));
    app.update();
    (app, window)
}

#[test]
fn the_click_that_brings_the_focus_back_counts_where_the_mouse_is() {
    // A window of the system gets the focus before the click, a page after it.
    for focus_first in [true, false] {
        let (mut app, window) = unfocused_app();
        let focus = WindowEvent::WindowFocused(WindowFocused {
            window,
            focused: true,
        });
        let button = |state| {
            WindowEvent::MouseButtonInput(MouseButtonInput {
                button: MouseButton::Left,
                state,
                window,
            })
        };
        // Over the window that is still out of focus.
        app.world_mut()
            .write_message(WindowEvent::CursorMoved(CursorMoved {
                window,
                position: Vec2::new(700.0, 300.0),
                delta: None,
            }));
        app.update();
        let press = button(ButtonState::Pressed);
        let events = if focus_first {
            [focus, press]
        } else {
            [press, focus]
        };
        app.world_mut().write_message_batch(events);
        app.update();
        let mouse = app.world().resource::<Controls>().contacts[MOUSE];
        assert_eq!(mouse.button, Some(MouseButton::Left), "{focus_first}");
        assert_eq!(mouse.from, [700, 300], "{focus_first}");
        app.world_mut().write_message(button(ButtonState::Released));
        app.update();
        let mouse = app.world().resource::<Controls>().contacts[MOUSE];
        assert_eq!(mouse.button, None, "{focus_first}");
    }
}

#[test]
fn the_touch_that_brings_the_focus_back_ends_with_the_finger() {
    let (mut app, window) = unfocused_app();
    let touch = |phase| {
        WindowEvent::TouchInput(TouchInput {
            phase,
            position: Vec2::new(700.0, 300.0),
            window,
            force: None,
            id: 7,
        })
    };
    app.world_mut().write_message_batch([
        touch(TouchPhase::Started),
        WindowEvent::WindowFocused(WindowFocused {
            window,
            focused: true,
        }),
    ]);
    app.update();
    let finger = |app: &App| app.world().resource::<Controls>().contacts[FINGER].button;
    assert!(finger(&app).is_some());
    app.world_mut().write_message(touch(TouchPhase::Ended));
    app.update();
    assert_eq!(finger(&app), None);
}

#[test]
fn first_person_takes_the_mouse_and_turns_with_it() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, super::InputPlugin));
    let window = app.world_mut().spawn(CursorOptions::default()).id();
    let check = |app: &mut App, key: Option<(KeyCode, &str)>, grab_mode, yaw| {
        if let Some((key_code, text)) = key {
            app.world_mut()
                .write_message(WindowEvent::KeyboardInput(KeyboardInput {
                    key_code,
                    logical_key: Key::Character(text.into()),
                    state: ButtonState::Pressed,
                    text: Some(text.into()),
                    repeat: false,
                    window,
                }));
        }
        app.world_mut()
            .write_message(WindowEvent::MouseMotion(MouseMotion {
                delta: Vec2::new(100.0, 0.0),
            }));
        app.update();
        let cursor = app.world().get::<CursorOptions>(window).unwrap();
        assert_eq!(
            (cursor.grab_mode, cursor.visible),
            (grab_mode, grab_mode == CursorGrabMode::None)
        );
        assert_eq!(app.world().resource::<Intent>().yaw, yaw);
    };
    let v = Some((KeyCode::KeyV, "v"));
    let menu = Some((KeyCode::Backslash, "\\"));
    check(&mut app, None, CursorGrabMode::None, 0.0);
    // What the mouse does right after the key counts, even within a frame.
    check(&mut app, v, CursorGrabMode::Locked, 15.0);
    check(&mut app, None, CursorGrabMode::Locked, 30.0);
    // The menu needs the mouse.
    check(&mut app, menu, CursorGrabMode::None, 30.0);
    app.world_mut().resource_mut::<UiState>().menu = false;
    check(&mut app, None, CursorGrabMode::Locked, 45.0);
    check(&mut app, v, CursorGrabMode::None, 45.0);
}

// --- Compared with C++, see scripts/cp437_reference/record_input.cpp ---

/// The rows of a recording as inputs and outputs.
fn recorded(text: &'static str) -> impl Iterator<Item = (Vec<&'static str>, Vec<&'static str>)> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (input, output) = line.split_once(':').expect("colon");
            (
                input.split_whitespace().collect(),
                output.split_whitespace().collect(),
            )
        })
}

fn number<T: std::str::FromStr>(field: &str) -> T {
    field.parse().ok().expect("number")
}

#[test]
fn movement_matches_the_cp437_runtime() {
    use KeyCode::*;
    const KEYS: [KeyCode; 20] = [
        KeyW, KeyA, KeyS, KeyD, ArrowUp, ArrowLeft, ArrowDown, ArrowRight, ShiftLeft, ShiftRight,
        Insert, PageDown, F2, KeyE, Delete, PageUp, F1, KeyQ, Digit2, KeyX,
    ];
    let rows = recorded(include_str!("../../tests/golden/cp437_input/forces.txt"));
    let mut compared = 0;
    for (row, expected) in rows {
        let int = |i: usize| number::<i32>(row[i]);
        let mut game = Game::new();
        let yaw = number(row[1]);
        game.intent.yaw = yaw;
        game.intent.fly = int(8) != 0;
        game.situation.grounded_bee = int(9) != 0;
        game.ui.inventory = int(7) != 0;
        game.areas.scene_shift = int(5);
        let keys = u32::from_str_radix(row[6], 16).unwrap();
        let held = KEYS.iter().enumerate().filter(|(i, _)| keys >> i & 1 != 0);
        game.controls.keys = held.map(|(_, &key)| key).collect();
        let contact = |role| Contact {
            role,
            from: [int(11), int(12)],
            position: [int(13), int(14)],
            ..Default::default()
        };
        let turn = contact(Role::Turn { side: int(15) });
        let contacts = &mut game.controls.contacts;
        match row[10] {
            "0" => {}
            "1" => contacts[0] = contact(Role::Walk),
            "2" => contacts[1] = contact(Role::Walk),
            "3" => contacts[0] = contact(Role::Drag { start_yaw: yaw }),
            "4" => contacts[2] = turn,
            _ => (contacts[1], contacts[2]) = (contact(Role::Walk), turn),
        }
        for (i, axis) in [0, 1, 4, 5].into_iter().enumerate() {
            game.pad.set_axis(axis, number(row[16 + i]));
        }
        let look: f32 = number(row[20]);
        game.ui.first_person = look != 0.0;
        game.controls.look_yaw = look;
        game.controls.last_update = Some(game.now - number::<u64>(row[0]));

        let mut input = game.input();
        input.screen = Screen {
            size: [int(2), int(3)],
            cells: [int(4), 50],
            font: [10, 16],
            origin: [0, 0],
        };
        input.move_player();
        let [x, y, z] = game.intent.force;
        for (value, expected) in [x, y, z, game.intent.yaw].into_iter().zip(&expected) {
            let expected: f32 = number(expected);
            assert!(
                (value - expected).abs() < 1e-4,
                "{row:?}: {:?} instead of {expected:?}",
                game.intent
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 1500);
}

#[test]
fn gamepad_mapping_matches_the_cp437_runtime() {
    let rows = recorded(include_str!("../../tests/golden/cp437_input/gamepad.txt"));
    let mut pad = Mapping::default();
    let mut compared = 0;
    for (row, expected) in rows {
        let changed = match row[0] {
            "map" => {
                let bytes = (0..row[3].len()).step_by(2);
                let bytes = bytes.map(|i| u8::from_str_radix(&row[3][i..i + 2], 16).unwrap());
                pad = Mapping::new(number(row[1]), number(row[2]), bytes.collect());
                let axes = (0..AXES).map(|axis| pad.axis_output(axis));
                let buttons = (0..BUTTONS).map(|button| pad.button_output(button));
                axes.chain(buttons).map(|value| value.to_string()).collect()
            }
            kind => {
                let (input, value) = (number(row[1]), number(row[2]));
                let changed = if kind == "a" {
                    pad.set_axis(input, value)
                } else {
                    pad.set_button(input, value)
                };
                let text = changed.into_iter().map(|output| match output {
                    PadOutput::Axis(axis, value) => format!("a{axis}={value}"),
                    PadOutput::Button(button, value) => format!("b{button}={value}"),
                });
                text.collect::<Vec<_>>()
            }
        };
        assert_eq!(changed, expected, "row {}: {row:?}", compared + 1);
        compared += 1;
    }
    assert_eq!(compared, 120 * 61);
}

#[test]
fn margins_are_outside_of_the_grid() {
    let screen = Screen::from(CellLayout::new(4, [2000, 1100]));
    assert_eq!(screen.cell([39, 10]), [-1, 269]);
    assert_eq!(screen.cell([40, 9]), [0, 270]);
    assert_eq!(screen.cell([40, 1089]), [0, 0]);
    assert_eq!(screen.cell([1959, 1090]), [479, -1]);
}
