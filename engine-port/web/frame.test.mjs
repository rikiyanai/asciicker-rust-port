import {test} from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import vm from "node:vm";

test("one display frame per second must not reset the recovery timer", () => {
  const source = readFileSync(new URL("./page.js", import.meta.url), "utf8");
  const start = source.indexOf("function installFrameRecovery()");
  assert.ok(start > 0);
  let id = 0, now = 0, focus = true;
  const pending = new Map(), timers = new Map(), events = {}, samples = [];
  const listen = (type, fn) => { events[type] = fn; };
  const window = {
    requestAnimationFrame(fn) { pending.set(++id, fn); return id; },
    cancelAnimationFrame(key) { pending.delete(key); },
    addEventListener: listen,
  };
  const document = {hasFocus: () => focus, visibilityState: "visible", addEventListener: listen};
  vm.runInNewContext(source.slice(start) + "\ninstallFrameRecovery();", {
    window, document, performance: {now: () => now},
    setTimeout(fn, delay) { timers.set(++id, {fn, delay}); return id; },
    clearTimeout(key) { timers.delete(key); }
  });
  const frame = () => window.requestAnimationFrame(t => samples.push(t));
  const alarm = () => [...timers.values()][0];
  const display = (key, t) => {
    const run = pending.get(key);
    pending.delete(key);
    now = t;
    run(t);
  };
  const first = frame(), late = pending.get(first);
  assert.equal(alarm().delay, 80);
  const {fn} = alarm();
  timers.clear();
  now = 80;
  fn();
  late(79);
  assert.deepEqual(samples, [80]);
  now += 10;
  const second = frame();
  assert.ok(alarm().delay < 7);
  display(second, 1000);
  const third = frame();
  assert.ok(alarm().delay < 17);
  display(third, 1017);
  const fourth = frame();
  assert.equal(alarm().delay, 80);
  focus = false; events.blur();
  assert.equal(timers.size, 0);
  document.visibilityState = "hidden";
  focus = true; events.focus();
  assert.equal(timers.size, 0);
  document.visibilityState = "visible"; events.visibilitychange();
  assert.equal(timers.size, 1);
  window.cancelAnimationFrame(fourth);
  assert.equal(timers.size + pending.size, 0);
});
