import assert from "node:assert/strict";
import { test } from "node:test";
import { readGameFile } from "./download.js";

function split(bytes, headers) {
  return new Response(new ReadableStream({
    start(controller) {
      for (const byte of bytes) controller.enqueue(Uint8Array.of(byte));
      controller.close();
    },
  }), { headers });
}

test("streamed wasm is ready to instantiate even on a generic file host", async () => {
  const bytes = [0,97,115,109,1,0,0,0];
  const seen = [];
  const module = await readGameFile(split(bytes), bytes.length, p => seen.push(p), true);
  assert.ok(await WebAssembly.instantiate(module) instanceof WebAssembly.Instance);
  assert.equal(seen.pop(), 1);
  assert.ok(seen.length && seen.every(p => p < 1));
});

test("map bytes survive chunk boundaries and progress paints at most once per percent", async () => {
  const bytes = new Uint8Array(4096).map((_, i) => i);
  const seen = [];
  assert.deepEqual(await readGameFile(split(bytes), bytes.length, p => seen.push(p)), bytes);
  assert.equal(seen.at(-1), 1);
  assert.ok(seen.length <= 100);
});

test("compressed lengths are not decoded sizes and unknown lengths work", async () => {
  const bytes = Uint8Array.of(4,5,6);
  assert.deepEqual(await readGameFile(split(bytes, {"Content-Encoding":"gzip"}), 12, () => {}), bytes);
  assert.deepEqual(await readGameFile(split(bytes), 0, () => {}), bytes);
});

test("truncated and overlong packs cannot start a game", async () => {
  for (const size of [1, 3]) {
    await assert.rejects(readGameFile(split([1,2]), size, () => {}), /download/);
  }
});

test("every byte chunk keeps slow downloads alive without repainting", async () => {
  for (const known of [true, false]) {
    let ticks = 0;
    const seen = [];
    const bytes = new Uint8Array(512);
    const result = await readGameFile(split(bytes, {"Content-Encoding":"gzip"}),
      known ? bytes.length : 88, p => seen.push(p), false, () => ticks++, known);
    assert.deepEqual(result, bytes);
    assert.equal(ticks, bytes.length);
    assert.equal(seen.length, known ? 100 : 1);
  }
});
