import test from "node:test";
import assert from "node:assert/strict";
import { transition } from "./motion.js";

test("camera starts, brief stalls, stops and opposing legs remain readable", () => {
  const s = {};
  for (const sign of [1,-1]) {
    for (const dx of [.1,.3,.5,0,.7,.6,.4,.2,.1,0,0,0]) {
      transition(s, dx*sign, 0, dx === .5 ? 42 : 16);
    }
    assert.match(s.report, /frames 8 gap 42ms/);
    assert.match(s.report, /in  0.10 0.30 0.50/);
    assert.match(s.report, /0.40 0.20 0.10/);
    assert.match(s.report, /peak 0.70 pauses 1/);
  }
  transition(s, 0, 0, 200);
  assert.match(s.report, /#2 reverse/);
});
