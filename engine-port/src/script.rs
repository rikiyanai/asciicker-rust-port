//! Player scripts in the game: runs what the local player enters, lets `onSay` decide what is
//! said, and calls `onFrame`. See the crate `asciicker_script`.

use std::collections::VecDeque;
use std::time::Duration;

use asciicker_script::{Outcome, Scripts, Values};
use asciicker_sim::protocol::snapshot_state;
use bevy::ecs::system::SystemParam;
use bevy::platform::cell::SyncCell;
use bevy::prelude::*;

use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::game::WaterLevel;
use crate::game::state::GameState;
use crate::input::Intent;
use crate::render::camera::GameCamera;
use crate::screenshot::inverse_length;
use crate::session::{Game, SessionSet};
use crate::terminal::ansi::CP437;
use crate::ui::talk::{EnteredText, SayText, talk};
use crate::ui::talkbox::script;
use crate::ui::{UiCells, UiSet, color};

/// What scripts print is shown for this long, and at most so many rows of it.
const SHOWN: Duration = Duration::from_secs(8);
const MOST_ROWS: usize = 8;
/// The lowest of these rows.
const FIRST_ROW: i32 = 4;

pub struct ScriptPlugin;

impl Plugin for ScriptPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayerScripts>()
            .init_resource::<Printed>()
            .add_systems(OnEnter(GameState::Loading), forget_requests)
            .add_systems(Update, enter.after(talk).before(SessionSet))
            .add_systems(
                PostUpdate,
                (call_on_frame, show).chain().in_set(UiSet::Script),
            );
    }
}

/// Lives as long as the program, like in C++: a new game keeps what scripts have set.
#[derive(Resource)]
struct PlayerScripts {
    scripts: SyncCell<Scripts>,
    /// Scripts that scripts have said.
    waiting: Vec<Vec<u8>>,
}

impl Default for PlayerScripts {
    fn default() -> Self {
        Self {
            scripts: SyncCell::new(Scripts::default()),
            waiting: Vec::new(),
        }
    }
}

/// The last lines that scripts have printed, in CP437, whether they are errors, and when.
#[derive(Resource, Default)]
struct Printed(VecDeque<(Vec<u8>, bool, Duration)>);

/// The game as scripts see it and what they can change.
#[derive(SystemParam)]
struct World<'w> {
    game: Res<'w, Game>,
    water: Res<'w, WaterLevel>,
    camera: Res<'w, GameCamera>,
    time: Res<'w, Time>,
    intent: ResMut<'w, Intent>,
    says: MessageWriter<'w, SayText>,
    printed: ResMut<'w, Printed>,
}

impl World<'_> {
    fn values(&self) -> Values {
        let client = self.game.client();
        let me = client.and_then(|client| client.me()).map(|me| &me.state);
        let [x, y, z] = inverse_length(self.camera.light_dir);
        Values {
            pos: me.map_or([f32::NAN; 3], |me| me.pos),
            dir: me.map_or(f32::NAN, |me| me.dir),
            yaw: me.map_or(f32::NAN, |_| self.intent.yaw),
            name: client.map_or_else(String::new, |client| client.name().to_string()),
            mount: me.map_or(0, |me| me.mount.into()),
            action: me.map_or(0, |me| me.combat.into()),
            movement: self.intent.scripted,
            water: self.water.0 * HEIGHT_SCALE as f32,
            light: [x, y, z, self.camera.light_ambient],
            is_grounded: me.is_some_and(|me| me.state_flags & snapshot_state::GROUNDED != 0),
        }
    }

    /// Does what a script wants.
    fn obey(&mut self, outcome: Outcome, waiting: &mut Vec<Vec<u8>>) {
        self.intent.scripted = outcome.movement;
        self.intent.jump |= outcome.jumps;
        for text in outcome.said {
            let text = to_cp437(text.split('\0').next().unwrap_or_default());
            if let Some(script) = script(&text) {
                waiting.push(script.to_vec());
            } else if !text.is_empty() {
                self.says.write(SayText(text));
            }
        }
        for line in outcome.printed {
            info!("{line}");
            self.print(&line, false);
        }
        if let Some(error) = outcome.error {
            let line = format!("Exception: {error}");
            warn!("{line}");
            self.print(&line, true);
        }
    }

    fn print(&mut self, text: &str, is_error: bool) {
        for line in text.lines() {
            if self.printed.0.len() == MOST_ROWS {
                self.printed.0.pop_front();
            }
            let line = (to_cp437(line), is_error, self.time.elapsed());
            self.printed.0.push_back(line);
        }
    }
}

fn to_unicode(text: &[u8]) -> String {
    let characters = text.iter().map(|&c| match c {
        // Scripts have line breaks, not the signs that share their numbers.
        ..128 => char::from(c),
        _ => CP437[usize::from(c)].chars().next().unwrap_or(' '),
    });
    characters.collect()
}

fn to_cp437(text: &str) -> Vec<u8> {
    let character = |c: char| {
        if c.is_ascii() {
            return c as u8;
        }
        let known = (128..=255u8).find(|&i| CP437[usize::from(i)].starts_with(c));
        known.unwrap_or(b'?')
    };
    text.chars().map(character).collect()
}

fn forget_requests(
    mut scripts: ResMut<PlayerScripts>,
    mut intent: ResMut<Intent>,
    mut printed: ResMut<Printed>,
) {
    scripts.waiting.clear();
    intent.scripted = [0.0; 3];
    printed.0.clear();
}

fn enter(
    mut entered: MessageReader<EnteredText>,
    mut player: ResMut<PlayerScripts>,
    mut world: World,
) {
    let PlayerScripts { scripts, waiting } = &mut *player;
    let scripts = scripts.get();
    for source in std::mem::take(waiting) {
        let outcome = scripts.run(&to_unicode(&source), &world.values());
        world.obey(outcome, waiting);
    }
    for EnteredText(text) in entered.read() {
        if let Some(source) = script(text) {
            let outcome = scripts.run(&to_unicode(source), &world.values());
            world.obey(outcome, waiting);
            continue;
        }
        let (is_allowed, outcome) = scripts.say(&to_unicode(text), &world.values());
        world.obey(outcome, waiting);
        if is_allowed {
            world.says.write(SayText(text.clone()));
        }
    }
}

fn call_on_frame(mut player: ResMut<PlayerScripts>, mut world: World) {
    let PlayerScripts { scripts, waiting } = &mut *player;
    let outcome = scripts.get().frame(&world.values());
    world.obey(outcome, waiting);
}

fn show(mut cells: ResMut<UiCells>, mut printed: ResMut<Printed>, time: Res<Time>) {
    if printed.0.is_empty() {
        return;
    }
    let now = time.elapsed();
    printed
        .0
        .retain(|(_, _, at)| now.saturating_sub(*at) < SHOWN);
    for (y, (line, is_error, _)) in (FIRST_ROW..).zip(printed.0.iter().rev()) {
        let fg = if *is_error {
            color::YELLOW
        } else {
            color::WHITE
        };
        cells.label(1, y, line, fg, color::BLACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_survive_the_way_through_unicode() {
        let bytes: Vec<u8> = (0..=254).collect();
        assert_eq!(to_cp437(&to_unicode(&bytes)), bytes);
        assert_eq!(to_unicode(b"a\n\x81"), "a\nü");
        assert_eq!(to_cp437("é€"), [130, b'?']);
    }
}
