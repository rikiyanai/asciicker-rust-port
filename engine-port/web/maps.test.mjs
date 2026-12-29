import assert from "node:assert/strict";
import { test } from "node:test";
import { aboutServer, featuredMaps, findMap, memoryForMap, playButton, shortName, wantedBy } from "./maps.js";

const entry = (map, title) => ({ map: `assets/${map}`, title });

test("the town reserves the larger browser heap", () => {
  assert.equal(memoryForMap("assets/a3d/numabe_town/output.a3d"), 266);
  assert.equal(memoryForMap("assets/a3d/output.a3d"), 140);
});
const LIST = [
  entry("original_game_map_y8.a3d", "ORIGINAL MAP"),
  entry("a3d/numabe/big_map.a3d", "BIG MAP"),
  entry("a3d/big_map.a3d", "BIG MAP"),
  entry("a3d/very_big_map.a3d", "VERY BIG MAP"),
];

test("featured maps use actual paths and never substitute similarly named maps", () => {
  const maps = [entry("a3d/other/output.a3d", "OTHER"), entry("a3d/featured/sbu_work.a3d", "SBU CAMPUS"),
    entry("a3d/featured/game_map_y8.a3d", "MOON"), entry("a3d/numabe_town/output.a3d", "NUMABE")];
  assert.deepEqual(featuredMaps(maps), [maps[2], maps[1], maps[3]]);
});

test("every map is found again by its short name, also those of the same file name", () => {
  for (const map of LIST) {
    assert.equal(findMap(LIST, shortName(map.map)), map);
    assert.equal(findMap(LIST, map.map), map);
  }
  assert.equal(shortName(LIST[1].map), "numabe/big_map.a3d");
});

test("old addresses with only the end of a path still work", () => {
  assert.equal(findMap(LIST, "a3d/big_map.a3d"), LIST[2]);
  assert.equal(findMap(LIST.slice(0, 2), "big_map.a3d"), LIST[1]);
  assert.equal(findMap(LIST, "map.a3d"), undefined);
  assert.equal(findMap(LIST, ""), undefined);
});

test("an address without map and server leaves the choice to the player", () => {
  assert.equal(wantedBy({}, LIST), undefined);
  assert.equal(wantedBy({ server: undefined, map: null }, LIST), undefined);
});

test("addresses with a map or a server choose that", () => {
  assert.deepEqual(wantedBy({ map: "very_big_map.a3d" }, LIST), { map: LIST[3] });
  assert.deepEqual(wantedBy({ map: "gone.a3d" }, LIST), { missing: "gone.a3d" });
  assert.deepEqual(wantedBy({ server: "a:1", map: "big_map.a3d" }, LIST), { server: "a:1" });
});

test("a server tells its map before somebody joins", () => {
  const health = { map: "assets/a3d/big_map.a3d", connected_players: 2 };
  const about = aboutServer("example.org", health, LIST, LIST[0]);
  assert.equal(about.map, LIST[2]);
  assert.match(about.text, /^example\.org plays on BIG MAP\. The server decides.* now: 2\.$/);
});

test("nobody joins a server on a map that the page does not have", () => {
  const about = aboutServer("example.org", { map: "assets/a3d/new.a3d" }, LIST, LIST[0]);
  assert.equal(about.map, undefined);
  assert.match(about.text, /new\.a3d, which this page does not have/);
});

test("a server that says nothing is not passed off as another", () => {
  for (const health of [null, undefined, { process_alive: true }]) {
    const about = aboutServer("old:8080", health, LIST, LIST[0]);
    assert.equal(about.map, LIST[0]);
    assert.match(about.text, /does not say.*draws ORIGINAL MAP/);
  }
});

test("the game cannot be started without a choice", () => {
  const choice = { map: LIST[0] };
  assert.deepEqual(playButton({ progress: 1 }), { text: "CHOOSE A MAP", isReady: false });
  assert.deepEqual(playButton({ progress: 0.309, choice }), { text: "LOADING 30 %", isReady: false });
  assert.deepEqual(playButton({ progress: 1, choice }), { text: "PLAY", isReady: true });
  assert.equal(playButton({ progress: 1, choice, isLost: true }).text, "RECONNECT");
});
