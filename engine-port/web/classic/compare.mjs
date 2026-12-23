// Compares the renderer of the port with the C++ one, both built for the map editor:
//   node web/classic/compare.mjs CPP_FOLDER PORT_FOLDER MAP.a3d [MESH_FOLDER]
// Loads a map in each, looks at it from many places and prints how many cells and answers differ.
// The shadows of a large map take the C++ one an hour, so its result can be kept:
//   node web/classic/compare.mjs --run CPP_FOLDER MAP.a3d MESH_FOLDER RESULT.json
// and given instead of the folder.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const SIZES = [[80, 45], [160, 90]];
const PICKS = [[0.5, 0.5], [0.2, 0.3], [0.7, 0.2], [0.4, 0.8], [0.9, 0.9]];

if (process.argv[2] === "--run") {
  const [folder, map, meshes, out, ...place] = process.argv.slice(3);
  await run(...[folder, map, meshes, out].map((file) => path.resolve(file)), place.map(Number));
} else {
  compare(...process.argv.slice(2));
}

function compare(cpp, port, map, meshes = path.join(path.dirname(map), "meshes")) {
  const result = (folder, place = []) => {
    if (folder.endsWith(".json")) return JSON.parse(fs.readFileSync(folder));
    const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "compare-")), "frames.json");
    const script = fileURLToPath(import.meta.url);
    const inputs = [folder, map, meshes, out].map((file) => path.resolve(file));
    const { status } = spawnSync(process.execPath, [script, "--run", ...inputs, ...place], { stdio: "inherit" });
    if (status !== 0) process.exit(1);
    const frames = JSON.parse(fs.readFileSync(out));
    fs.rmSync(path.dirname(out), { recursive: true });
    return frames;
  };
  const expected = result(cpp);
  // The port starts on land if the map does not say where, C++ at 0, 0.
  const { x, y } = expected.frames[0].answers[0];
  const found = result(port, [x, y]);
  let [cells, differentCells, answers, differentAnswers] = [0, 0, 0, 0];
  for (const [i, frame] of expected.frames.entries()) {
    const other = found.frames[i];
    const [a, b] = [frame, other].map(({ cells }) => Buffer.from(cells, "base64"));
    let different = 0;
    // The fourth byte means nothing.
    for (let at = 0; at < a.length; at += 4) {
      if (a.readUIntLE(at, 3) !== b.readUIntLE(at, 3)) different++;
    }
    cells += a.length / 4;
    differentCells += different;
    if (different) console.log(`${frame.name}: ${different} of ${a.length / 4} cells`);
    for (const [k, answer] of frame.answers.entries()) {
      answers++;
      if (!isSame(answer, other.answers[k])) {
        differentAnswers++;
        console.log(`${frame.name}:\n  C++  ${JSON.stringify(answer)}\n  port ${JSON.stringify(other.answers[k])}`);
      }
    }
  }
  console.log(`${differentCells} of ${cells} cells and ${differentAnswers} of ${answers} answers differ`);
  for (const [name, { times }] of Object.entries({ "C++": expected, port: found })) {
    console.log(`${name}: ${JSON.stringify(times)}`);
  }
  process.exitCode = differentCells + differentAnswers > 0 ? 1 : 0;
}

// The C++ code computes with less precision here, and its numbers of instances are addresses.
function isSame(a, b) {
  // Where there is nothing, C++ gives a place far below the map.
  if (a?.z === -1000000) return b.hit === false;
  if (typeof a === "number") return Math.abs(a - b) <= Math.max(0.01, Math.abs(a) * 2e-6);
  if (typeof a !== "object" || a === null) return a === b;
  const keys = Object.keys(a).filter((key) => key !== "id");
  return keys.length === Object.keys(b ?? {}).filter((key) => key !== "id").length &&
    keys.every((key) => isSame(a[key], b[key]));
}

async function run(folder, map, meshes, out, [homeX, homeY]) {
  const clock = performance.now.bind(performance);
  let time = 1000;
  performance.now = () => time;
  const module = await start(folder);
  const call = (name, result, ...values) =>
    module.ccall(name, result, values.map((value) => (typeof value === "string" ? "string" : "number")), values);
  const json = (name, ...values) => JSON.parse(call(name, "string", ...values));

  module.FS.mkdirTree("/map/meshes");
  module.FS.writeFile("/map/output.a3d", fs.readFileSync(map));
  for (const [from, to] of [[meshes, "/map/meshes"], [map.replace(/\.a3d$/, ".sprites"), "/map/output.sprites"]]) {
    if (!fs.existsSync(from)) continue;
    module.FS.mkdirTree(to);
    for (const file of fs.readdirSync(from, { withFileTypes: true })) {
      if (file.isFile()) module.FS.writeFile(`${to}/${file.name}`, fs.readFileSync(path.join(from, file.name)));
    }
  }
  const times = {};
  const measure = (name, action) => {
    const began = clock();
    const result = action();
    times[name] = Math.round(clock() - began);
    return result;
  };
  call("ClassicSetLoadOptions", null, 1);
  if (!measure("load_ms", () => call("ClassicLoadMap", "number", "/map/output.a3d", "/map/meshes"))) {
    throw new Error("the map was not loaded");
  }
  measure("shadows_ms", () => {
    while (call("ClassicBakeTerrainDark", "number", 512) > 0);
  });
  const home = json("ClassicGetCameraJson");
  if (homeX !== undefined) Object.assign(home, { x: homeX, y: homeY });
  const frames = [];
  const look = (name, [width, height], view) => {
    call("ClassicSetCamera", null, view.x, view.y, view.z, view.yaw, view.zoom, view.perspective);
    const at = call("ClassicRender", "number", width, height);
    const cells = Buffer.from(module.HEAPU8.slice(at, at + width * height * 4)).toString("base64");
    const answers = [json("ClassicGetCameraJson"), json("ClassicProjectJson", view.x, view.y, view.z)];
    for (const [x, y] of PICKS) {
      answers.push(json("ClassicPickJson", Math.floor(x * width), Math.floor(y * height)));
    }
    frames.push({ name, cells, answers });
  };
  let number = 0;
  for (const [dx, dy] of [[0, 0], [150, 0], [-90, 210], [300, -300], [-600, -150]]) {
    const [x, y] = [home.x + dx, home.y + dy];
    const ground = json("ClassicGroundJson", x, y);
    for (const perspective of [0, 1]) {
      for (const [yaw, zoom] of [[45, 1], [130, 1.5], [250, 0.5]]) {
        time += 700;
        const view = { x, y, z: Math.max(ground.terrain_z, 0), yaw, zoom, perspective };
        const size = SIZES[number++ % SIZES.length];
        look(`${dx},${dy} yaw ${yaw} zoom ${zoom} perspective ${perspective}`, size, view);
        frames.at(-1).answers.push(ground);
      }
    }
  }
  const view = { ...home, z: Math.max(json("ClassicGroundJson", home.x, home.y).top_z, 0), zoom: 1, yaw: 45 };
  call("ClassicSetMinimap", null, 0);
  look("without minimap", SIZES[1], view);
  const named = frames.flatMap(({ answers }) => answers).find(({ inst }) => inst?.name);
  if (named) {
    const near = { ...view, x: named.x, y: named.y, z: named.z };
    look("a mesh", SIZES[1], near);
    const hidden = call("ClassicSetInstVisible", "number", named.inst.name, 0);
    look("without the mesh", SIZES[1], near);
    const shown = call("ClassicSetInstVisible", "number", named.inst.name, 1);
    look("the mesh again", SIZES[1], near);
    frames.at(-1).answers.push({ hidden, shown });
  }
  const sprite = [map.replace(/\.a3d$/, ".sprites")].flatMap((folder) =>
    fs.existsSync(folder) ? fs.readdirSync(folder).map((file) => path.join(folder, file)) : [])[0];
  if (sprite) {
    module.FS.writeFile("/map/preview.xp", fs.readFileSync(sprite));
    const add = () => call("ClassicPreviewSpriteAdd", "number", "/map/preview.xp", view.x, view.y, view.z + 100, 0);
    const slots = [add(), add()];
    look("with a sprite", SIZES[1], view);
    call("ClassicPreviewSpriteRemove", null, slots[0]);
    slots.push(add());
    slots.forEach((slot) => call("ClassicPreviewSpriteRemove", null, slot));
    look("without the sprite", SIZES[1], view);
    frames.at(-1).answers.push({ slots });
  }
  const began = clock();
  const count = 50;
  for (let i = 0; i < count; i++) call("ClassicRender", "number", 160, 90);
  times.frame_160x90_ms = Math.round((clock() - began) / count * 100) / 100;
  fs.writeFileSync(out, JSON.stringify({ frames, times }));
  process.exit(0);
}

function start(folder) {
  const file = (name) => fs.readFileSync(path.join(folder, name));
  process.chdir(folder);
  // What the script of Emscripten expects in node.
  globalThis.require = createRequire(import.meta.url);
  globalThis.__dirname = folder;
  globalThis.__filename = path.join(folder, "index.js");
  return new Promise((resolve, reject) => {
    globalThis.Module = {
      wasmBinary: file("index.wasm"),
      getPreloadedPackage: (name) => new Uint8Array(file(name)).buffer,
      onRuntimeInitialized: () => resolve(globalThis.Module),
      onAbort: reject,
    };
    vm.runInThisContext(file("index.js").toString(), { filename: "index.js" });
  });
}
