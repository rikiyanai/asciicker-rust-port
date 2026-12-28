import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addressWith, healthOf, isBrowserKey, originOf, playerName, serverHost, skinName,
} from "./address.js";

test("names are trimmed, limited and never empty", () => {
  assert.equal(playerName(null), "player");
  assert.equal(playerName("  ann "), "ann");
  assert.equal(playerName("x".repeat(40)).length, 30);
});

test("unknown skins are the first one", () => {
  const skins = ["adventurer", "witch"];
  assert.equal(skinName("Witch", skins), "witch");
  assert.equal(skinName("default", skins), "adventurer");
  assert.equal(skinName(undefined, skins), "adventurer");
});

test("servers lose scheme and path", () => {
  assert.equal(serverHost("wss://example.org/ws/y8/?a=1"), "example.org");
  assert.equal(serverHost(" 127.0.0.1:8080 "), "127.0.0.1:8080");
  assert.equal(serverHost(""), undefined);
});

test("a server that is busy is not the same as none", async () => {
  const answers = (status, text) => healthOf("", 1000, async () => new Response(text, { status }));
  const health = '{"process_alive":true,"map":"y8.a3d"}';
  assert.equal((await answers(200, health)).map, "y8.a3d");
  assert.equal((await answers(503, health)).map, "y8.a3d");
  assert.equal(await answers(404, "not found"), null);
  assert.equal(await answers(200, "<html>"), null);
  assert.equal(await answers(502, "bad gateway"), undefined);
  assert.equal(await healthOf("", 1000, () => Promise.reject(new TypeError())), undefined);
});

test("servers are asked as encrypted as the page, but for this computer", () => {
  assert.equal(originOf("example.org", "https:"), "https://example.org");
  assert.equal(originOf("example.org:8080", "http:"), "http://example.org:8080");
  assert.equal(originOf("127.0.0.1:8080", "https:"), "http://127.0.0.1:8080");
});

test("the address says what is played and forgets what was before", () => {
  const address = "https://example.org/?map=a.a3d&server=old";
  assert.equal(
    addressWith(address, { player: "ann b", server: "new:1", skin: "witch" }),
    "https://example.org/?server=new%3A1&player=ann+b&skin=witch",
  );
  assert.equal(
    addressWith(address, { player: "ann", map: "numabe/b.a3d", skin: "witch" }),
    "https://example.org/?map=numabe%2Fb.a3d&player=ann&skin=witch",
  );
});

test("the browser keeps full screen and zoom", () => {
  assert.ok(isBrowserKey({ code: "F11", key: "F11" }));
  assert.ok(isBrowserKey({ code: "Equal", key: "+", ctrlKey: true }));
  assert.ok(!isBrowserKey({ code: "Digit0", key: "0" }));
  assert.ok(!isBrowserKey({ code: "KeyW", key: "w", ctrlKey: true }));
});
