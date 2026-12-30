import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { keepMouse, pointerRatio } from "./mouse.js";

// A browser as far as the mouse goes: it answers requests later, and as the test says.
let answers;
let requests;
let game;
let screen;

class Element extends EventTarget {
  async requestPointerLock() {
    requests += 1;
    await undefined;
    const refusal = answers.shift();
    if (refusal) throw new DOMException("Mouse refused", refusal);
    document.pointerLockElement = this;
  }
}

class Document extends EventTarget {
  pointerLockElement = null;
  hidden = false;
  focused = true;

  hasFocus() {
    return this.focused;
  }

  exitPointerLock() {
    this.pointerLockElement = null;
  }
}

const click = async () => {
  screen.dispatchEvent(new Event("pointerdown"));
  await settled();
};
const settled = () => new Promise((resolve) => setImmediate(resolve));
const isTaken = () => document.pointerLockElement === game;

beforeEach(() => {
  Object.assign(globalThis, { Element, Document, document: new Document() });
  answers = [];
  requests = 0;
  game = new Element();
  screen = new Element();
  keepMouse(game, screen);
});

test("the game takes the mouse and gives it back", async () => {
  await click();
  assert.equal(requests, 0);
  await game.requestPointerLock();
  assert.ok(isTaken());
  await click();
  assert.equal(requests, 1);
  document.exitPointerLock();
  assert.ok(!isTaken());
  await click();
  assert.equal(requests, 1);
});

test("a refused mouse is no error, and a click takes it", async () => {
  answers = ["WrongDocumentError", "NotAllowedError"];
  await game.requestPointerLock();
  assert.ok(!isTaken());
  await click();
  assert.ok(!isTaken());
  await click();
  assert.ok(isTaken());
});

test("after losing the mouse, wait for a click in the active tab", async () => {
  await game.requestPointerLock();
  document.pointerLockElement = null;
  document.dispatchEvent(new Event("pointerlockchange"));
  document.hidden = true;
  await click();
  document.hidden = false;
  document.focused = false;
  await click();
  document.focused = true;
  assert.equal(requests, 1);
  await click();
  assert.equal(requests, 2);
  assert.ok(isTaken());
});

test("a late grant in a browser without lock promises cannot trap the mouse", async (t) => {
  t.mock.method(Element.prototype, "requestPointerLock", () => {});
  await game.requestPointerLock();
  document.exitPointerLock();
  document.pointerLockElement = game;
  document.dispatchEvent(new Event("pointerlockchange"));
  assert.ok(!isTaken());
});

test("leaving first person leaves another element's mouse alone", async () => {
  const other = new Element();
  document.pointerLockElement = other;
  await game.requestPointerLock();
  document.exitPointerLock();
  assert.equal(requests, 0);
  assert.equal(document.pointerLockElement, other);
});

test("a click takes the mouse again after Escape", async () => {
  await game.requestPointerLock();
  document.pointerLockElement = null; // As the browser does it, without asking the page.
  await click();
  assert.ok(isTaken());
});

test("the mouse is free if first person ends before the browser answers", async () => {
  const answered = game.requestPointerLock();
  document.exitPointerLock();
  await answered;
  assert.ok(!isTaken());
});

test("map gestures hit backing pixels after browser zoom or a viewport override", () => {
  const canvas = { width: 492, getBoundingClientRect: () => ({ width: 393.6 }) };
  for (const density of [1, 1.25, 2, 3]) {
    const scale = density * pointerRatio(canvas, density);
    assert.equal(Math.round(764 * scale), 955);
    assert.equal(Math.round(232 * scale), 290);
    assert.equal(Math.round(366 * scale), 458);
  }
  canvas.getBoundingClientRect = () => ({ width: 0 });
  assert.equal(pointerRatio(canvas, 2), 1);
});
