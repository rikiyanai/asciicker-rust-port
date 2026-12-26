import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { keepMouse } from "./mouse.js";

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
    if (refusal) throw new DOMException(refusal, "NotAllowedError");
    document.pointerLockElement = this;
  }
}

class Document {
  pointerLockElement = null;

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
  answers = ["in the background", "too soon"];
  await game.requestPointerLock();
  assert.ok(!isTaken());
  await click();
  assert.ok(!isTaken());
  await click();
  assert.ok(isTaken());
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
