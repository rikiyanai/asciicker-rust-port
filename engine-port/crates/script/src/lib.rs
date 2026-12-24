//! Runs the JavaScript that a player types into the talk box.
//!
//! Scripts see the object `ak` (see `ak.js`) and the function `akPrint`, and neither files,
//! nor the network, nor other programs. The game gives [`Values`] to every call and gets an
//! [`Outcome`] back. What scripts store in `this`, and the functions they give to `ak.onSay`
//! and `ak.onFrame`, are kept until the [`Scripts`] are dropped.
//!
//! The engine runs in a thread of its own: it ends long scripts by itself, but some built-in
//! functions cannot be stopped, and those must not stop the game either.
//!
//! In a browser the scripts run in the page, like in C++, and nothing can stop them there.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod engine;
#[cfg(not(target_arch = "wasm32"))]
mod worker;

#[cfg(target_arch = "wasm32")]
use browser::Worker;
#[cfg(not(target_arch = "wasm32"))]
use worker::Worker;

/// What scripts can ask for.
#[derive(Debug, Clone, PartialEq)]
pub struct Values {
    /// Of the player as the server knows them, `z` in raw heights. NaN before it does.
    pub pos: [f32; 3],
    /// Degrees.
    pub dir: f32,
    pub yaw: f32,
    pub name: String,
    /// 0 nothing, 1 wolf, 2 bee.
    pub mount: i32,
    /// 0 nothing, 1 attack.
    pub action: i32,
    /// The last [`Outcome::movement`].
    pub movement: [f32; 3],
    /// Raw height.
    pub water: f32,
    /// Direction and ambience.
    pub light: [f32; 4],
    pub is_grounded: bool,
}

/// What a script wants and tells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// Added to how the player moves: to the right and forward. The third number is the
    /// share, 0 to 1, that is taken away from the keys.
    pub movement: [f32; 3],
    pub jumps: bool,
    pub said: Vec<String>,
    /// Lines for the player.
    pub printed: Vec<String>,
    pub error: Option<String>,
}

enum Call {
    Run(String),
    Say(String),
    Frame,
}

struct Answer {
    outcome: Outcome,
    is_allowed: bool,
    /// Whether something was given to `onSay` and `onFrame`.
    handles: [bool; 2],
}

impl Answer {
    fn unchanged(values: &Values) -> Self {
        Self {
            outcome: Outcome {
                movement: values.movement,
                ..Outcome::default()
            },
            is_allowed: true,
            handles: [false; 2],
        }
    }
}

/// The scripts of one player.
#[derive(Default)]
pub struct Scripts {
    worker: Option<Worker>,
    handles: [bool; 2],
    last_frame_error: Option<String>,
}

impl Scripts {
    pub fn run(&mut self, script: &str, values: &Values) -> Outcome {
        self.last_frame_error = None;
        self.call(Call::Run(script.to_string()), values).outcome
    }

    /// Whether `onSay` lets the player say something.
    pub fn say(&mut self, text: &str, values: &Values) -> (bool, Outcome) {
        if !self.handles[0] {
            return (true, Answer::unchanged(values).outcome);
        }
        let answer = self.call(Call::Say(text.to_string()), values);
        (answer.is_allowed, answer.outcome)
    }

    /// Calls what was given to `onFrame`. Errors that repeat are told once.
    pub fn frame(&mut self, values: &Values) -> Outcome {
        if !self.handles[1] {
            return Answer::unchanged(values).outcome;
        }
        let mut outcome = self.call(Call::Frame, values).outcome;
        if outcome.error.is_some() {
            if outcome.error == self.last_frame_error {
                outcome.error = None;
            } else {
                self.last_frame_error.clone_from(&outcome.error);
            }
        }
        outcome
    }

    fn call(&mut self, call: Call, values: &Values) -> Answer {
        let worker = self.worker.get_or_insert_with(Worker::new);
        let answer = worker.call(call, values).unwrap_or_else(|| {
            self.worker = None;
            let mut answer = Answer::unchanged(values);
            answer.outcome.error =
                Some("this does not end; everything that scripts had set is lost".to_string());
            answer
        });
        self.handles = answer.handles;
        answer
    }
}
