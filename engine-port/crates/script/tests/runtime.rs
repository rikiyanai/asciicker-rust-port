//! Scripts do the same as in the C++ runtime, recorded by `scripts/cp437_reference/record_script.*`.

use asciicker_script::{Scripts, Values};
use serde_json::{Value, json};

/// The same values are in `record_script.cpp`.
fn values(movement: [f32; 3]) -> Values {
    Values {
        pos: [12.34, -5.6, 1234.5],
        dir: 123.4,
        yaw: -45.25,
        name: "Ann".to_string(),
        mount: 2,
        action: 1,
        movement,
        water: 55.0,
        light: [1.0, 0.0, 1.0, 0.5],
        is_grounded: true,
    }
}

/// The texts of the engines differ for errors that they throw themselves.
fn kind(error: &str) -> &str {
    let kinds = ["TypeError", "SyntaxError", "RangeError", "URIError"];
    let kind = kinds.iter().find(|kind| error.starts_with(**kind));
    kind.map_or(error, |kind| *kind)
}

#[test]
fn scripts_do_what_they_do_in_the_runtime() {
    let results = include_str!("../../../tests/golden/cp437_script/results.json");
    let games: Vec<Vec<Value>> = serde_json::from_str(results).unwrap();
    assert_eq!(games.iter().flatten().count(), 53);
    for steps in games {
        let mut scripts = Scripts::default();
        let mut movement = [0.0; 3];
        for step in steps {
            let values = values(movement);
            let mut is_allowed = None;
            let outcome = if let Some(script) = step["run"].as_str() {
                scripts.run(script, &values)
            } else if let Some(text) = step["say"].as_str() {
                let (allowed, outcome) = scripts.say(text, &values);
                is_allowed = Some(allowed);
                outcome
            } else {
                scripts.frame(&values)
            };
            movement = outcome.movement;
            let recorded: [f32; 3] = serde_json::from_value(step["movement"].clone()).unwrap();
            assert_eq!(movement, recorded, "{step}");
            assert_eq!(json!(outcome.jumps), step["jumps"], "{step}");
            assert_eq!(json!(outcome.said), step["said"], "{step}");
            assert_eq!(json!(outcome.printed), step["printed"], "{step}");
            assert_eq!(is_allowed, step["isAllowed"].as_bool(), "{step}");
            let error = outcome.error.as_deref().map(kind);
            assert_eq!(error, step["error"].as_str().map(kind), "{step}");
        }
    }
}
