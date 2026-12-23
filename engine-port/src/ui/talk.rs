//! Talking: the box the local player types into, what others say, the stored phrases and
//! the keyboard on the screen.

use std::time::Duration;

use bevy::prelude::*;

use super::cells::UiCells;
use super::data::SpeechFeed;
use super::keyboard::{KeyboardLook, KeyboardPainter};
use super::talkbox::{MAX_LEN, TalkBox, script};
use super::{UiSet, state};
use crate::asset_loader::constants::{SPRITE_GLYPH_FULL_BLOCK, SPRITE_TRANSPARENT_INDEX};
use crate::game::state::GameState;
use crate::input::{Action, Gamepad, OnScreenKeyboard, Switch, UiAreas, UiState, UiTarget};
use crate::render::camera::GameCamera;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{SpriteQueue, SpriteRenderEntry, angle_index};
use crate::render::types::AnsiCell;
use crate::settings::Settings;
use crate::system_sets::{CharacterSet, RenderSet};

/// Something the local player says, for the server: 1 to 255 characters in CP437.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SayText(pub Vec<u8>);

/// A script the local player has typed, without the `\` before it. It is not said.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct RunScript(pub Vec<u8>);

/// Rows between the place of a speaker and the tail of the box.
const TAIL: i32 = 8;
/// What was said is gone when it has risen by more rows than this.
const MAX_RISE: i32 = 30;
/// The cursor is on for this long, then as long off.
const BLINK: Duration = Duration::from_millis(533);
/// Greatest distance between the player and the sprite that shows them.
const SAME_PLACE: f32 = 0.5;

/// What the local player is typing.
#[derive(Resource, Default)]
struct OwnTalk {
    talk: TalkBox,
    /// The cursor blinks since then.
    blink_from: Duration,
}

/// Rows of the keyboard that are below the edge. `None` before it was shown.
#[derive(Resource, Default)]
struct KeyboardSlide(Option<i32>);

/// The sprite of the local player in this frame.
#[derive(Resource, Default)]
struct OwnSprite(Option<SpriteRenderEntry>);

pub(super) struct TalkPlugin;

impl Plugin for TalkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Action>()
            .add_message::<SayText>()
            .add_message::<RunScript>()
            .init_resource::<UiState>()
            .init_resource::<UiAreas>()
            .init_resource::<OnScreenKeyboard>()
            .init_resource::<Gamepad>()
            .init_resource::<Settings>()
            .init_resource::<KeyboardPainter>()
            .init_resource::<GameCamera>()
            .init_resource::<SpriteQueue>()
            .init_resource::<SpriteRegistry>()
            .init_resource::<OwnTalk>()
            .init_resource::<KeyboardSlide>()
            .init_resource::<OwnSprite>()
            .add_systems(Update, talk)
            .add_systems(
                PostUpdate,
                (
                    find_own_sprite
                        .after(CharacterSet::SpritePush)
                        .before(RenderSet::Pipeline),
                    (|mut areas: ResMut<UiAreas>| areas.clear()).in_set(UiSet::Begin),
                    draw_speech.in_set(UiSet::Speech),
                    (draw_own_talk, mark_own_sprite)
                        .chain()
                        .in_set(UiSet::TalkBox),
                    draw_keyboard
                        .in_set(UiSet::Keyboard)
                        .run_if(in_state(GameState::Playing)),
                ),
            );
    }
}

fn talk(
    mut actions: MessageReader<Action>,
    mut own: ResMut<OwnTalk>,
    mut ui: ResMut<UiState>,
    mut settings: ResMut<Settings>,
    mut says: MessageWriter<SayText>,
    mut scripts: MessageWriter<RunScript>,
    time: Res<Time>,
) {
    for action in actions.read() {
        let now = time.elapsed();
        match *action {
            Action::Switched(Switch::Talk, _) => own.talk = TalkBox::default(),
            Action::Type(c) => {
                own.talk.input(c);
                own.blink_from = now;
            }
            Action::Cursor(cursor) => {
                own.talk.move_cursor(cursor);
                own.blink_from = now;
            }
            Action::SendTalk => {
                let text = std::mem::take(&mut own.talk).text().to_vec();
                if let Some(script) = script(&text) {
                    scripts.write(RunScript(script.to_vec()));
                } else if !text.is_empty() {
                    says.write(SayText(text));
                }
                // The empty box starts without its cursor.
                own.blink_from = now.saturating_sub(BLINK);
            }
            Action::Say(i) => {
                let phrase = &settings.phrases[i];
                if !phrase.is_empty() {
                    let length = phrase.len().min(MAX_LEN);
                    says.write(SayText(phrase.as_bytes()[..length].to_vec()));
                }
            }
            Action::StorePhrase(i) => {
                settings.phrases[i] = String::from_utf8_lossy(own.talk.text()).into();
            }
            Action::RecallPhrase(i) => own.talk = TalkBox::new(settings.phrases[i].as_bytes()),
            _ => {}
        }
        ui.talk_empty = own.talk.text().is_empty();
    }
}

/// Rows a text has risen by since it was said. Long ones stay longer.
fn rise(length: usize, age: Duration) -> i32 {
    let row = 100_000 + length as u128 * 400_000 / 255;
    (age.as_micros() / row) as i32
}

fn draw_speech(
    mut cells: ResMut<UiCells>,
    mut feed: ResMut<SpeechFeed>,
    camera: Res<GameCamera>,
    time: Res<Time>,
) {
    if feed.0.is_empty() {
        return;
    }
    let age = |said_at| time.elapsed().saturating_sub(said_at);
    feed.0
        .retain(|speech| rise(speech.text.len(), age(speech.said_at)) <= MAX_RISE);
    for speech in &feed.0 {
        if let Some([x, y]) = camera.project_to_cell(speech.pos) {
            let y = y + TAIL + rise(speech.text.len(), age(speech.said_at));
            let talk = TalkBox::new(&speech.text);
            talk.paint(&mut cells, x, y, false, Some(&speech.speaker));
        }
    }
}

fn draw_own_talk(
    mut cells: ResMut<UiCells>,
    own: Res<OwnTalk>,
    ui: Res<UiState>,
    shown: Res<state::UiState>,
    mut areas: ResMut<UiAreas>,
    time: Res<Time>,
) {
    if !ui.talk {
        return;
    }
    let x = cells.width() / 2 + shown.scene_shift / 2;
    let y = cells.height() / 2 + TAIL;
    let blinks = time.elapsed().saturating_sub(own.blink_from).as_millis() / BLINK.as_millis();
    let is_cursor_on = blinks.is_multiple_of(2);
    own.talk.paint(&mut cells, x, y, is_cursor_on, None);
    for [x, y, width, height] in own.talk.areas(x, y) {
        areas.add(UiTarget::Character, x, y, width, height);
    }
}

fn find_own_sprite(queue: Res<SpriteQueue>, camera: Res<GameCamera>, mut own: ResMut<OwnSprite>) {
    let distance = |entry: &SpriteRenderEntry| {
        (entry.pos[0] - camera.pos[0]).hypot(entry.pos[1] - camera.pos[1])
    };
    let characters = queue.entries().iter().filter(|entry| entry.is_character);
    let nearest = characters.min_by(|a, b| distance(a).total_cmp(&distance(b)));
    own.0 = nearest
        .filter(|entry| distance(entry) < SAME_PLACE)
        .cloned();
}

fn is_solid(cell: &AnsiCell) -> bool {
    cell.fg != SPRITE_TRANSPARENT_INDEX && !matches!(cell.gl, 0 | b' ')
        || cell.bk != SPRITE_TRANSPARENT_INDEX && cell.gl != SPRITE_GLYPH_FULL_BLOCK as u8
}

/// Touching the own sprite opens the talk box.
fn mark_own_sprite(
    own: Res<OwnSprite>,
    sprites: Res<SpriteRegistry>,
    camera: Res<GameCamera>,
    mut areas: ResMut<UiAreas>,
) {
    let Some(entry) = &own.0 else { return };
    let Some(atlas) = sprites.loaded.get(&entry.sprite_name) else {
        return;
    };
    let Some([x, y]) = camera.project_to_cell(entry.pos) else {
        return;
    };
    let anim = if entry.anim < atlas.anims.len() {
        entry.anim
    } else {
        0
    };
    let angle = angle_index(entry.yaw - camera.yaw, atlas.angles);
    let frame = atlas.frame(anim, entry.frame % atlas.anims[anim], angle, false);
    let [anchor_x, anchor_y, _] = atlas.anchors[0];
    for (row, line) in (0..).zip(frame.chunks(atlas.frame_size[0])) {
        for (column, cell) in (0..).zip(line) {
            if is_solid(cell) {
                let [x, y] = [x - anchor_x / 2 + column, y - anchor_y / 2 + row];
                areas.add(UiTarget::Character, x, y, 1, 1);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_keyboard(
    mut cells: ResMut<UiCells>,
    ui: Res<UiState>,
    shown: Res<state::UiState>,
    keyboard: Res<OnScreenKeyboard>,
    pad: Res<Gamepad>,
    painter: Res<KeyboardPainter>,
    mut slide: ResMut<KeyboardSlide>,
    mut areas: ResMut<UiAreas>,
) {
    let height = KeyboardPainter::height(cells.width());
    let hidden = slide.0.unwrap_or(height).min(height);
    if ui.keyboard || hidden < height {
        let look = KeyboardLook::new(&keyboard, pad.connected(), hidden);
        painter.paint(&mut cells, &look);
    }
    if ui.keyboard {
        for ((row, column), [x, y, width, height]) in painter.areas(cells.width()) {
            areas.add(UiTarget::KeyCap { row, column }, x, y, width, height);
        }
    }
    let step = if ui.keyboard {
        -shown.slide_steps
    } else {
        shown.slide_steps
    };
    slide.0 = Some((hidden + step).clamp(0, height));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Cursor;
    use crate::output::ascii_cell_grid::AsciiCellGrid;
    use crate::ui::UiPlugin;
    use crate::ui::data::Speech;
    use bevy::state::app::StatesPlugin;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(GameState::Playing)
            .insert_resource(AsciiCellGrid::new(100, 60))
            .add_plugins(UiPlugin);
        app
    }

    fn send(app: &mut App, actions: &[Action]) {
        app.world_mut().write_message_batch(actions.to_vec());
        app.update();
    }

    fn said(app: &mut App) -> Vec<Vec<u8>> {
        let mut messages = app.world_mut().resource_mut::<Messages<SayText>>();
        messages.drain().map(|text| text.0).collect()
    }

    fn typed(text: &str) -> Vec<Action> {
        text.bytes().map(Action::Type).collect()
    }

    #[test]
    fn what_is_typed_is_sent_and_the_box_is_empty_again() {
        let mut app = app();
        send(&mut app, &[Action::Switched(Switch::Talk, true)]);
        send(&mut app, &typed("hllo"));
        assert!(!app.world().resource::<UiState>().talk_empty);
        send(
            &mut app,
            &[
                Action::Cursor(Cursor::LineStart),
                Action::Cursor(Cursor::Right),
                Action::Type(b'e'),
                Action::SendTalk,
            ],
        );
        assert_eq!(said(&mut app), [b"hello"]);
        assert!(app.world().resource::<UiState>().talk_empty);
    }

    #[test]
    fn scripts_are_not_said() {
        let mut app = app();
        send(&mut app, &typed("\\ak.jump()"));
        send(&mut app, &[Action::SendTalk]);
        assert!(said(&mut app).is_empty());
        let mut scripts = app.world_mut().resource_mut::<Messages<RunScript>>();
        let scripts: Vec<_> = scripts.drain().collect();
        assert_eq!(scripts, [RunScript(b"ak.jump()".to_vec())]);
    }

    #[test]
    fn phrases_are_stored_recalled_and_said() {
        let mut app = app();
        send(&mut app, &[Action::Say(1)]);
        assert!(said(&mut app).is_empty(), "nothing is stored yet");
        send(&mut app, &typed("hi"));
        send(&mut app, &[Action::StorePhrase(1), Action::Type(b'!')]);
        assert_eq!(app.world().resource::<Settings>().phrases[1], "hi");
        send(&mut app, &[Action::Say(1)]);
        assert_eq!(said(&mut app), [b"hi"]);
        send(&mut app, &[Action::RecallPhrase(1), Action::SendTalk]);
        assert_eq!(said(&mut app), [b"hi"]);
    }

    #[test]
    fn speech_rises_and_goes_away() {
        let ms = Duration::from_millis;
        assert_eq!([0, 99, 100, 3000].map(|t| rise(0, ms(t))), [0, 0, 1, 30]);
        assert_eq!([499, 500].map(|t| rise(255, ms(t))), [0, 1]);

        let mut app = app();
        let mut feed = app.world_mut().resource_mut::<SpeechFeed>();
        feed.0.push(Speech {
            speaker: b"me".to_vec(),
            text: b"hi".to_vec(),
            pos: [0.0; 3],
            said_at: Duration::ZERO,
        });
        app.update();
        assert_eq!(app.world().resource::<SpeechFeed>().0.len(), 1);
        let mut time = app.world_mut().resource_mut::<Time<Virtual>>();
        time.set_max_delta(Duration::from_secs(60));
        time.advance_by(Duration::from_secs(4));
        app.update();
        assert!(app.world().resource::<SpeechFeed>().0.is_empty());
    }

    #[test]
    fn the_keyboard_slides_in_and_its_keys_can_be_hit() {
        let mut app = app();
        app.world_mut().resource_mut::<UiState>().keyboard = true;
        app.update();
        let hidden = |app: &App| app.world().resource::<KeyboardSlide>().0;
        let start = hidden(&app).unwrap();
        assert!(start < KeyboardPainter::height(100));
        (0..60).for_each(|_| app.update());
        assert_eq!(hidden(&app), Some(0));
        let areas = app.world().resource::<UiAreas>();
        // The lower left key is the left shift key.
        let hit = areas.hit([10, 3], |_| true);
        assert_eq!(hit, Some(UiTarget::KeyCap { row: 2, column: 0 }));

        app.world_mut().resource_mut::<UiState>().keyboard = false;
        (0..60).for_each(|_| app.update());
        assert_eq!(hidden(&app), Some(KeyboardPainter::height(100)));
        assert_eq!(
            app.world().resource::<UiAreas>().hit([10, 3], |_| true),
            None
        );
    }
}
