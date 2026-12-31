import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (name) => readFileSync(new URL(name, import.meta.url), "utf8").replace(/\r/g, "");
const css = read("page.css").replace(/\/\*[\s\S]*?\*\//g, "");

/** The last value that a rule with exactly these selectors gives. */
function valueOf(selectors, property) {
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(([, s]) => s.trim() === selectors);
  const values = rules.flatMap(([, , body]) => body.split(";"))
    .map((line) => line.split(":").map((part) => part.trim()))
    .filter(([name]) => name === property);
  return values.at(-1)?.[1];
}

test("a tap in the game selects nothing, the menus and their fields stay selectable", () => {
  for (const property of ["-webkit-user-select", "user-select"]) {
    assert.equal(valueOf("html, body", property), "none");
    assert.equal(valueOf(".overlay", property), "text");
  }
  assert.equal(valueOf("html, body", "-webkit-touch-callout"), "none");
  assert.equal(valueOf(".overlay", "-webkit-touch-callout"), "default");
  // Everything that has to stay selectable is in an overlay, and the game is not.
  const html = read("index.html");
  const game = html.indexOf('id="game"');
  const login = html.indexOf('id="login" class="overlay"');
  assert.ok(game > 0 && game < login);
  for (const id of ["player", "skin", "error", "help-card"]) {
    assert.ok(html.indexOf(`id="${id}"`) > login, id);
  }
});

test("what was selected in the menu is given up when the game goes on", () => {
  const js = read("page.js");
  const start = js.indexOf("function showCard(");
  const calls = [];
  const element = (id) => ({ focus: () => calls.push(`focus ${id}`) });
  const getSelection = () => ({ removeAllRanges: () => calls.push("clear") });
  const showCard = new Function("element", "stopRain", "getSelection", "buttonOf", "choice", "isStarted",
    `${js.slice(start, js.indexOf("\n}\n", start) + 2)} return showCard;`,
  )(element, () => {}, getSelection, () => undefined, undefined, true);
  showCard(true);
  assert.deepEqual(calls, ["focus play"]);
  showCard(false);
  assert.deepEqual(calls, ["focus play", "clear", "focus game"]);
});
