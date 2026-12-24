//! What scripts can do, what they cannot, and what happens when they do not end.

use std::time::{Duration, Instant};

use asciicker_script::{Outcome, Scripts, Values};

fn values() -> Values {
    Values {
        pos: [1.5, -2.0, 300.0],
        dir: 90.0,
        yaw: -45.0,
        name: "Zoë".to_string(),
        mount: 1,
        action: 0,
        movement: [0.0; 3],
        water: 55.0,
        light: [1.0, 0.0, 1.0, 0.5],
        is_grounded: true,
    }
}

fn run(scripts: &mut Scripts, script: &str) -> Outcome {
    scripts.run(script, &values())
}

/// The lines that a script prints which must not fail.
fn printed(scripts: &mut Scripts, script: &str) -> Vec<String> {
    let outcome = run(scripts, script);
    assert_eq!(outcome.error, None, "{script}");
    outcome.printed
}

fn error(scripts: &mut Scripts, script: &str) -> String {
    let error = run(scripts, script).error;
    error.unwrap_or_else(|| panic!("no error: {script}"))
}

#[test]
fn every_query_gives_the_value_of_the_game() {
    let mut scripts = Scripts::default();
    for (script, expected) in [
        ("const p = []; ak.getPos(p); akPrint(p)", "1.5,-2,300"),
        ("const p = [7]; ak.getPos(p, 1); akPrint(p)", "7,1.5,-2,300"),
        ("akPrint(ak.getDir(), ak.getYaw())", "90 -45"),
        ("akPrint(ak.getName(), ak.getName().length)", "Zoë 3"),
        ("akPrint(ak.getMount(), ak.getAction())", "1 0"),
        ("const m = []; ak.getMoveIntent(m); akPrint(m)", "0,0,0"),
        ("akPrint(ak.getWater())", "55"),
        (
            "const l = new Float32Array(4); ak.getLight(l); akPrint(l)",
            "1,0,1,0.5",
        ),
        ("akPrint(ak.isGrounded())", "true"),
    ] {
        assert_eq!(printed(&mut scripts, script), [expected], "{script}");
    }
    let unknown = Values {
        pos: [f32::NAN; 3],
        ..values()
    };
    let outcome = scripts.run("const p = []; ak.getPos(p); akPrint(p)", &unknown);
    assert_eq!(outcome.printed, ["NaN,NaN,NaN"]);
}

#[test]
fn requests_come_back_to_the_game() {
    let mut scripts = Scripts::default();
    let outcome = run(
        &mut scripts,
        "ak.requestMove([9, 0.5, -1, 1], 1); ak.requestJump(); ak.requestSay('hi'); ak.requestSay(12);
         const m = []; ak.getMoveIntent(m); akPrint(m)",
    );
    let expected = Outcome {
        movement: [0.5, -1.0, 1.0],
        jumps: true,
        said: vec!["hi".to_string(), "12".to_string()],
        printed: vec!["0.5,-1,1".to_string()],
        error: None,
    };
    assert_eq!(outcome, expected);

    let moved = Values {
        movement: outcome.movement,
        ..values()
    };
    assert_eq!(scripts.run("1", &moved).movement, [0.5, -1.0, 1.0]);
    // What is missing is 0, not NaN.
    let outcome = run(&mut scripts, "ak.requestMove([1, 1 / 0])");
    assert_eq!(outcome.movement, [1.0, 0.0, 0.0]);
}

#[test]
fn only_what_is_stored_in_this_is_kept() {
    let mut scripts = Scripts::default();
    run(&mut scripts, "this.count = 1; let own = 2; var other = 3");
    let script = "this.count++; akPrint(this.count, typeof own, typeof other)";
    assert_eq!(printed(&mut scripts, script), ["2 undefined undefined"]);
    // A comment at the end hides nothing of what follows.
    assert_eq!(printed(&mut scripts, "akPrint(this.count) // two"), ["2"]);
    assert_eq!(
        printed(&mut Scripts::default(), "akPrint(this.count)"),
        ["undefined"]
    );
}

#[test]
fn on_say_can_block_what_the_player_says() {
    let mut scripts = Scripts::default();
    assert!(scripts.say("hello", &values()).0, "without a handler");
    run(
        &mut scripts,
        "ak.onSay(text => { this.heard = text; if (text == 'zero') return 0; return text != 'secret' })",
    );
    let mut is_allowed = |text| scripts.say(text, &values()).0;
    assert!(is_allowed("hello"));
    assert!(!is_allowed("secret"));
    assert!(is_allowed("zero"), "only false blocks");
    assert_eq!(printed(&mut scripts, "akPrint(this.heard)"), ["zero"]);

    run(
        &mut scripts,
        "ak.onSay(text => { ak.requestJump(); nothing() })",
    );
    let (is_allowed, outcome) = scripts.say("hello", &values());
    assert!(is_allowed && outcome.jumps);
    assert_eq!(
        outcome.error.unwrap(),
        "ReferenceError: nothing is not defined"
    );

    run(&mut scripts, "ak.onSay(null)");
    assert_eq!(scripts.say("hello", &values()).1, Outcome::default());
}

#[test]
fn on_frame_is_called_every_frame() {
    let mut scripts = Scripts::default();
    assert_eq!(scripts.frame(&values()), Outcome::default());
    run(
        &mut scripts,
        "this.n = 0; ak.onFrame(() => ak.requestMove([++this.n, 0, 0]))",
    );
    let x = [1, 2].map(|_| scripts.frame(&values()).movement[0]);
    assert_eq!(x, [1.0, 2.0]);

    // The same error is told only once.
    run(&mut scripts, "ak.onFrame(() => { this.n++; oops() })");
    let errors = [1, 2].map(|_| scripts.frame(&values()).error);
    assert_eq!(
        errors,
        [
            Some("ReferenceError: oops is not defined".to_string()),
            None
        ]
    );
    assert_eq!(printed(&mut scripts, "akPrint(this.n)"), ["4"]);
}

#[test]
fn errors_are_told() {
    let mut scripts = Scripts::default();
    for (script, expected) in [
        ("nothing", "ReferenceError: nothing is not defined"),
        ("throw 'my own'", "my own"),
        ("throw new Error('oops')", "Error: oops"),
    ] {
        assert_eq!(error(&mut scripts, script), expected);
    }
    assert!(error(&mut scripts, "1 +").starts_with("SyntaxError: "));
    assert!(error(&mut scripts, "ak.getPos()").starts_with("TypeError: "));
    // What was done before stays done.
    let outcome = run(&mut scripts, "akPrint('before'); ak.requestJump(); nothing");
    assert!(outcome.jumps && outcome.printed == ["before"]);
}

#[test]
fn scripts_that_take_too_long_are_stopped() {
    let mut scripts = Scripts::default();
    run(&mut scripts, "this.kept = 1");
    for script in [
        "for (;;);",
        "try { for (;;); } catch { } finally { akPrint(1) }",
        "const f = n => n < 2 ? n : f(n - 1) + f(n - 2); f(60)",
        "[2, 1].sort(() => { for (;;); })",
        "/(a+)+b/.test('a'.repeat(100))",
        "(async () => { for (;;) await 0 })()",
    ] {
        assert_eq!(
            error(&mut scripts, script),
            "this takes too long",
            "{script}"
        );
    }
    assert_eq!(printed(&mut scripts, "akPrint(this.kept)"), ["1"]);

    run(
        &mut scripts,
        "ak.onFrame(() => { for (;;); }); ak.onSay(() => { for (;;); })",
    );
    let error = scripts.frame(&values()).error;
    assert_eq!(error.unwrap(), "onFrame takes too long and is switched off");
    assert_eq!(scripts.frame(&values()), Outcome::default());
    let (is_allowed, outcome) = scripts.say("hello", &values());
    assert!(is_allowed);
    assert_eq!(
        outcome.error.unwrap(),
        "onSay takes too long and is switched off"
    );
    assert_eq!(scripts.say("hello", &values()).1, Outcome::default());
}

#[test]
fn what_cannot_be_stopped_is_given_up() {
    let mut scripts = Scripts::default();
    run(&mut scripts, "this.kept = 1; ak.onFrame(() => {})");
    let started = Instant::now();
    let expected = "this does not end; everything that scripts had set is lost";
    assert_eq!(
        error(&mut scripts, "[].reverse.call({ length: 2 ** 53 })"),
        expected
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(scripts.frame(&values()), Outcome::default());
    assert_eq!(printed(&mut scripts, "akPrint(this.kept)"), ["undefined"]);
}

#[test]
fn memory_and_requests_are_limited() {
    let mut scripts = Scripts::default();
    for script in [
        "let s = 'x'; for (;;) s += s",
        "new Array(1e8).fill(0)",
        "const a = []; for (;;) a.push(new Array(1000).fill(0))",
        "const f = () => f() + 1; f()",
    ] {
        error(&mut scripts, script);
        assert_eq!(printed(&mut scripts, "akPrint(1)"), ["1"], "{script}");
    }
    let outcome = run(
        &mut scripts,
        "for (let i = 0; i < 1e4; i++) { akPrint('x'.repeat(5000)); ak.requestSay(i) }",
    );
    assert_eq!((outcome.printed.len(), outcome.said.len()), (101, 16));
    assert_eq!(outcome.printed[0].len(), 1000);
    assert_eq!(outcome.printed[100], "...");
}

#[test]
fn promises_run_after_the_script() {
    let mut scripts = Scripts::default();
    let script = "Promise.resolve().then(() => akPrint('later')); akPrint('now')";
    assert_eq!(printed(&mut scripts, script), ["now", "later"]);
}

#[test]
fn nothing_leads_out_of_the_engine() {
    let mut scripts = Scripts::default();
    for name in [
        "std",
        "os",
        "require",
        "process",
        "fetch",
        "XMLHttpRequest",
        "WebSocket",
        "Deno",
    ] {
        let script = format!("akPrint(typeof {name}, typeof globalThis.{name})");
        assert_eq!(printed(&mut scripts, &script), ["undefined undefined"]);
    }
    run(
        &mut scripts,
        "import('fs').then(() => { this.fs = 1 }, () => { this.fs = 0 })",
    );
    assert_eq!(printed(&mut scripts, "akPrint(this.fs)"), ["0"]);
    // `ak` cannot be changed.
    run(&mut scripts, "ak.getDir = () => 1");
    assert_eq!(printed(&mut scripts, "akPrint(ak.getDir())"), ["90"]);
}
