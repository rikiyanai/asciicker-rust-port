//! The thread with the engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::engine::Engine;
use crate::{Answer, Call, Values};

/// A script that is not stopped after this time is given up. It is long because everything
/// that was set is lost.
const PATIENCE: Duration = Duration::from_secs(1);
const THREAD_STACK: usize = 4 << 20;

pub(crate) struct Worker {
    calls: Sender<(Call, Values)>,
    answers: Receiver<Answer>,
    is_abandoned: Arc<AtomicBool>,
}

impl Worker {
    pub(crate) fn new() -> Self {
        let (calls, received) = channel::<(Call, Values)>();
        let (sender, answers) = channel();
        let is_abandoned = Arc::new(AtomicBool::new(false));
        let stop = is_abandoned.clone();
        let work = move || {
            let engine = Engine::new(stop).expect("an empty engine has enough memory");
            for (call, values) in received {
                if sender.send(engine.call(&call, &values)).is_err() {
                    break;
                }
            }
        };
        thread::Builder::new()
            .name("script".to_string())
            .stack_size(THREAD_STACK)
            .spawn(work)
            .expect("the system can start another thread");
        Self {
            calls,
            answers,
            is_abandoned,
        }
    }

    /// `None` if it does not end.
    pub(crate) fn call(&self, call: Call, values: &Values) -> Option<Answer> {
        self.calls.send((call, values.clone())).ok()?;
        self.answers.recv_timeout(PATIENCE).ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.is_abandoned.store(true, Ordering::Relaxed);
    }
}
