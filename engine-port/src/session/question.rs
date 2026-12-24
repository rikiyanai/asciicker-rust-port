//! Before joining a server, the question which map is played there.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use asciicker_sim::transport::{ServerAddress, announced_map};
use bevy::platform::cell::SyncCell;
use bevy::prelude::*;

use super::{Exit, StartSet, stop};
use crate::game::state::GameState;
use crate::maps::{MapChoice, find_shared};
use crate::ui::menu::Session;

pub struct QuestionPlugin;

impl Plugin for QuestionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Question>()
            .add_systems(OnEnter(GameState::Loading), ask.after(stop))
            .add_systems(
                Update,
                // The game starts a frame later, when the map counts as not loaded if it is another.
                take_answer
                    .run_if(in_state(GameState::Loading))
                    .after(StartSet),
            )
            .configure_sets(Update, StartSet.run_if(is_answered));
    }
}

/// Asked, but not answered yet.
#[derive(Resource, Default)]
struct Question(Option<SyncCell<Receiver<Option<String>>>>);

fn is_answered(question: Res<Question>) -> bool {
    question.0.is_none()
}

fn ask(session: Res<Session>, mut question: ResMut<Question>) {
    question.0 = None;
    let Session::Join { address } = &*session else {
        return;
    };
    let Ok(address) = address.parse::<ServerAddress>() else {
        return;
    };
    let (sender, answer) = channel();
    thread::spawn(move || {
        // Nobody listens any more if another game was started.
        let _ = sender.send(announced_map(&address));
    });
    question.0 = Some(SyncCell::new(answer));
}

/// Servers that say nothing are joined with the map that was chosen here.
fn take_answer(mut question: ResMut<Question>, mut choice: ResMut<MapChoice>, mut exit: Exit) {
    let Some(answer) = &mut question.bypass_change_detection().0 else {
        return;
    };
    let name = match answer.get().try_recv() {
        Err(TryRecvError::Empty) => return,
        Ok(name) => name,
        Err(TryRecvError::Disconnected) => None,
    };
    question.0 = None;
    let Some(name) = name else {
        return;
    };
    match find_shared(&name, &choice.map) {
        Some(map) if map == choice.map => {}
        Some(map) => choice.map = map,
        None => exit.show_menu(format!(
            "The server plays on a map that is not installed here: {name}"
        )),
    }
}
