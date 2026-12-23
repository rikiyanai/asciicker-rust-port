//! QuickJS with the object `ak`, limited in time and memory.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rquickjs::{Array, Context, Ctx, Error, Function, IntoJs, Object, Persistent, Runtime};

use crate::{Answer, Call, Outcome, Values};

const MOST_MEMORY: usize = 16 << 20;
const MOST_STACK: usize = 512 << 10;
/// QuickJS asks whether to go on after 10 000 loops and calls. That often a call may go on,
/// which takes about 20 ms. Counting instead of measuring treats slow computers alike.
const MOST_QUESTIONS: u32 = 50;

pub(crate) struct Engine {
    // Dropped in this order.
    glue: Persistent<Object<'static>>,
    context: Context,
    questions: Rc<Cell<u32>>,
}

impl Engine {
    /// `is_abandoned` ends whatever is running.
    pub(crate) fn new(is_abandoned: Arc<AtomicBool>) -> rquickjs::Result<Self> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(MOST_MEMORY);
        runtime.set_max_stack_size(MOST_STACK);
        let questions = Rc::new(Cell::new(0));
        let asked = questions.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            asked.set(asked.get() + 1);
            asked.get() > MOST_QUESTIONS || is_abandoned.load(Ordering::Relaxed)
        })));
        let context = Context::full(&runtime)?;
        let glue = context.with(|ctx| {
            let glue: Object = ctx.eval(include_str!("ak.js"))?;
            Ok::<_, Error>(Persistent::save(&ctx, glue))
        })?;
        Ok(Self {
            glue,
            context,
            questions,
        })
    }

    pub(crate) fn call(&self, call: &Call, values: &Values) -> Answer {
        self.questions.set(0);
        let mut is_too_long = false;
        let mut is_ended = false;
        let answer = self.context.with(|ctx| {
            let state = new_state(&ctx, values)?;
            if self.start(&ctx, call, state.clone()).is_err() {
                // What a script throws is in the state, unless it is stopped or there is no
                // memory left for that.
                ctx.catch();
                is_ended = true;
            }
            // Nobody hears of a promise that fails, as in C++.
            while !self.is_too_long() && ctx.drain_jobs().is_err() {}
            is_too_long = self.is_too_long();
            self.questions.set(0);
            read_answer(&state, values)
        });
        let mut answer = answer.unwrap_or_else(|_: Error| Answer::unchanged(values));
        if is_ended {
            answer.outcome.error = Some("out of memory".to_string());
        }
        if is_too_long {
            answer.outcome.error = Some(self.stop(call, &mut answer.handles));
        }
        answer
    }

    fn is_too_long(&self) -> bool {
        self.questions.get() > MOST_QUESTIONS
    }

    fn start<'js>(&self, ctx: &Ctx<'js>, call: &Call, state: Object<'js>) -> rquickjs::Result<()> {
        let glue = self.glue.clone().restore(ctx)?;
        let function = |name: &str| glue.get::<_, Function>(name);
        match call {
            Call::Run(script) => function("run")?.call((state, script)),
            Call::Say(text) => function("say")?.call((state, text)),
            Call::Frame => function("frame")?.call((state,)),
        }
    }

    /// Switches off what took too long, and tells the player.
    fn stop(&self, call: &Call, handles: &mut [bool; 2]) -> String {
        let (name, function) = match call {
            Call::Run(_) => return "this takes too long".to_string(),
            Call::Say(_) => ("say", "onSay"),
            Call::Frame => ("frame", "onFrame"),
        };
        let _ = self.context.with(|ctx| {
            let glue = self.glue.clone().restore(&ctx)?;
            glue.get::<_, Function>("forget")?.call::<_, ()>((name,))
        });
        handles[matches!(call, Call::Frame) as usize] = false;
        format!("{function} takes too long and is switched off")
    }
}

fn new_state<'js>(ctx: &Ctx<'js>, values: &Values) -> rquickjs::Result<Object<'js>> {
    let state = Object::new(ctx.clone())?;
    let list = |list: &[f32]| list.to_vec().into_js(ctx);
    state.set("pos", list(&values.pos)?)?;
    state.set("dir", values.dir)?;
    state.set("yaw", values.yaw)?;
    state.set("name", &*values.name)?;
    state.set("mount", values.mount)?;
    state.set("action", values.action)?;
    state.set("movement", list(&values.movement)?)?;
    state.set("water", values.water)?;
    state.set("light", list(&values.light)?)?;
    state.set("isGrounded", values.is_grounded)?;

    state.set("jumps", false)?;
    state.set("said", Array::new(ctx.clone())?)?;
    state.set("printed", Array::new(ctx.clone())?)?;
    state.set("isAllowed", true)?;
    state.set("handlesSay", false)?;
    state.set("handlesFrame", false)?;
    Ok(state)
}

fn read_answer(state: &Object, values: &Values) -> rquickjs::Result<Answer> {
    let movement: Vec<f32> = state.get("movement")?;
    Ok(Answer {
        outcome: Outcome {
            movement: movement.try_into().unwrap_or(values.movement),
            jumps: state.get("jumps")?,
            said: state.get("said")?,
            printed: state.get("printed")?,
            error: state.get("error")?,
        },
        is_allowed: state.get("isAllowed")?,
        handles: [state.get("handlesSay")?, state.get("handlesFrame")?],
    })
}
