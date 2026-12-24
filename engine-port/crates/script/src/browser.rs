//! The engine of the browser. Without `unsafe` its objects cannot be part of [`Worker`], which
//! the game wants to send between threads.

use std::cell::RefCell;

use js_sys::{Array, Function, Object, Reflect, eval};
use wasm_bindgen::{JsCast, JsValue};

use crate::{Answer, Call, Outcome, Values};

thread_local! {
    /// What `ak.js` returns.
    static GLUE: RefCell<JsValue> = const { RefCell::new(JsValue::UNDEFINED) };
}

pub(crate) struct Worker;

impl Worker {
    pub(crate) fn new() -> Self {
        GLUE.set(load().expect("ak.js is correct"));
        Self
    }

    pub(crate) fn call(&self, call: Call, values: &Values) -> Option<Answer> {
        let (name, text) = match call {
            Call::Run(script) => ("run", Some(script)),
            Call::Say(text) => ("say", Some(text)),
            Call::Frame => ("frame", None),
        };
        let glue = GLUE.with_borrow(JsValue::clone);
        let answer = || {
            let state = new_state(values)?;
            let function: Function = Reflect::get(&glue, &name.into())?.dyn_into()?;
            function.call2(&glue, &state, &text.into())?;
            read_answer(&state, values)
        };
        Some(answer().unwrap_or_else(|_: JsValue| Answer::unchanged(values)))
    }
}

fn load() -> Result<JsValue, JsValue> {
    let load: Function = eval(include_str!("browser.js"))?.dyn_into()?;
    load.call1(&JsValue::UNDEFINED, &include_str!("ak.js").into())
}

fn new_state(values: &Values) -> Result<Object, JsValue> {
    let list = |list: &[f32]| list.iter().copied().map(JsValue::from).collect::<Array>();
    let state = Object::new();
    for (name, value) in [
        ("pos", list(&values.pos).into()),
        ("dir", values.dir.into()),
        ("yaw", values.yaw.into()),
        ("name", values.name.as_str().into()),
        ("mount", values.mount.into()),
        ("action", values.action.into()),
        ("movement", list(&values.movement).into()),
        ("water", values.water.into()),
        ("light", list(&values.light).into()),
        ("isGrounded", values.is_grounded.into()),
        ("jumps", false.into()),
        ("said", Array::new().into()),
        ("printed", Array::new().into()),
        ("isAllowed", true.into()),
    ] {
        Reflect::set(&state, &name.into(), &value)?;
    }
    Ok(state)
}

fn read_answer(state: &Object, values: &Values) -> Result<Answer, JsValue> {
    let get = |name: &str| Reflect::get(state, &name.into());
    let is = |name: &str| get(name).map(|value| value.is_truthy());
    let list = |name: &str| get(name)?.dyn_into::<Array>();
    let texts = |name: &str| {
        let texts = list(name)?.into_iter().filter_map(|text| text.as_string());
        Ok::<_, JsValue>(texts.collect())
    };
    let numbers = list("movement")?.into_iter().filter_map(|n| n.as_f64());
    let movement: Vec<f32> = numbers.map(|n| n as f32).collect();
    Ok(Answer {
        outcome: Outcome {
            movement: movement.try_into().unwrap_or(values.movement),
            jumps: is("jumps")?,
            said: texts("said")?,
            printed: texts("printed")?,
            error: get("error")?.as_string(),
        },
        is_allowed: is("isAllowed")?,
        handles: [is("handlesSay")?, is("handlesFrame")?],
    })
}
