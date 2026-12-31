// The page around the game: name and server, download, sound, keys and errors.

import {
  addressWith, healthOf, isBrowserKey, originOf, playerName, serverHost, skinName,
} from "./address.js";
import { aboutServer, featuredMaps, findMap, memoryForMap, playButton, shortName, wantedBy } from "./maps.js";
import { transition } from "./motion.js";
import { keepMouse, pointerRatio } from "./mouse.js";
import { startRain, stopRain } from "./rain.js";
import { readGameFile } from "./download.js";

const SETTINGS = "asciicker.json"; // Of the game, which reads it when it starts.
let reservedMemory = 0; // Megabytes already reserved by the game.

const element = (id) => document.getElementById(id);
const parameters = new URLSearchParams(location.search);
let game; // The module of the game, once it is downloaded.
let files; // The files that every game needs.
let maps; // The list of maps, as the game takes it.
let list = []; // The same to read.
let build;
let progress = 0; // Of the download of the game, from 0 to 1.
let isStarted = false;
let isBroken = false;
/** `{ map }` of the list to play alone, or `{ isOwn }` or `{ isOther }` for a server. */
let choice;
let played; // The choice that was played last. None if the menu of the game started another one.
let isRequested = false; // The game that begins now, by this page.
let isLost = false; // The connection of the last game.
let gameState = "menu";
/** Host of the page if a game server is there, null if none is, undefined if that is not known. */
let ownHost;
let isAsking = false; // A server for its map, before joining it.
let hasAskedAgain = false; // The server of the page, since the page was opened.

export async function start(info) {
  build = info;
  startRain(element("rain"));
  const remembered = settings();
  element("player").value = parameters.get("player") ?? remembered.name ?? "";
  const skin = parameters.get("skin") ?? remembered.skin;
  element("skin").value = skinName(skin, [...element("skin").options].map(({ value }) => value));
  listen();
  if (!document.createElement("canvas").getContext("webgl2")) {
    return fail("This browser shows no WebGL 2, which the game needs.");
  }
  // Only the game itself. A map is not loaded before somebody wants to play it.
  await Promise.all([showMaps(), download()]).catch((error) =>
    fail(`The game cannot be downloaded: ${error.message}. Refresh the page.`),
  );
}

function settings() {
  try {
    return JSON.parse(localStorage.getItem(SETTINGS)) ?? {};
  } catch {
    return {};
  }
}

function remember(changes) {
  try {
    localStorage.setItem(SETTINGS, JSON.stringify({ ...settings(), ...changes }));
  } catch {
    // Not allowed; then they are typed again.
  }
}

/** Fills the list. Nothing is chosen unless the address of the page says what. */
async function showMaps() {
  const health = healthOf("", 5000);
  maps = await (await request("maps.json")).text();
  list = JSON.parse(maps);
  // Most servers answer at once. Then the list does not move any more.
  const late = new Promise((resolve) => setTimeout(resolve, 1500, "late"));
  const first = await Promise.race([health, late]);
  if (first !== "late") ownHost = first && location.host;

  const online = [];
  if (ownHost !== null) {
    online.push(row({ isOwn: true }, "THE SERVER OF THIS PAGE", "Asking for its map"));
  }
  online.push(row({ isOther: true }, "ANOTHER SERVER", "It decides which map is played."));
  const server = document.createElement("input");
  Object.assign(server, { id: "server", maxLength: 100, placeholder: "game.example.org:8080" });
  Object.assign(server, { autocomplete: "off", autocapitalize: "off", spellcheck: false });
  server.ariaLabel = "Address of the server";
  server.hidden = true;
  server.addEventListener("change", askOther);
  online.push(server);
  const featured = featuredMaps(list);
  const isFeatured = (map) => featured.includes(map);
  const rows = (maps) => maps.map((map) => row({ map },
    map.title === "MOON" ? "Moon (Y8 demo)" : map.title, isFeatured(map) ? "" : shortName(map.map)));
  // Keep the four shared maps first even on a host that advertises a server.
  const groups = [
    ["MAPS", rows(featured)],
    ["WITH OTHERS", online],
    ["OTHER SOLO MAPS", rows(list.filter((map) => !map.is_other && !isFeatured(map)))],
    ["TEST MAPS", rows(list.filter((map) => map.is_other && !isFeatured(map)))],
  ];
  if (ownHost === null) groups.push(...groups.splice(1, 1));
  element("list").replaceChildren(...groups.filter(([, rows]) => rows.length).flatMap(
    ([title, rows]) => [Object.assign(document.createElement("h3"), { textContent: title }), ...rows],
  ));

  const wanted = wantedBy(
    { server: serverHost(parameters.get("server")), map: parameters.get("map") }, list,
  );
  if (wanted?.missing) showError(`There is no map ${wanted.missing} here. Choose another one.`);
  if (wanted?.map) choose({ map: wanted.map });
  if (wanted?.server === location.host && ownHost !== null) {
    choose({ isOwn: true });
  } else if (wanted?.server) {
    server.value = wanted.server;
    choose({ isOther: true });
    askOther();
  }
  if (ownHost === null) return;
  const answer = await health;
  // Who has pressed PLAY meanwhile has a newer one.
  if (!hasAskedAgain) showOwn(answer);
}

/** A choice of the list. */
function row(value, title, note) {
  const row = document.createElement("label");
  row.className = "row";
  const button = Object.assign(document.createElement("input"), { type: "radio", name: "map" });
  button.choice = value;
  button.addEventListener("change", () => choose(value));
  const text = document.createElement("span");
  text.append(
    Object.assign(document.createElement("b"), { textContent: title }),
    Object.assign(document.createElement("small"), { textContent: note }),
  );
  row.append(button, text);
  return row;
}

const keyOf = (choice) => choice?.map?.map ?? Object.keys(choice ?? {})[0];

function buttonOf(choice) {
  const buttons = [...element("list").querySelectorAll("input[type=radio]")];
  return buttons.find((button) => keyOf(button.choice) === keyOf(choice));
}

function choose(value) {
  if (keyOf(value) !== keyOf(choice)) isLost = false;
  choice = value;
  const button = buttonOf(value);
  for (const other of element("list").querySelectorAll("input[type=radio]")) other.checked = false;
  if (button) {
    button.checked = true;
    button.parentElement.scrollIntoView({ block: "nearest" });
  } else {
    element("list").scrollTop = 0;
  }
  element("server").hidden = !choice?.isOther;
  showButton();
}

function describe(choice, title, note) {
  const row = buttonOf(choice)?.parentElement;
  if (!row) return;
  if (title) row.querySelector("b").textContent = title;
  row.querySelector("small").textContent = note;
}

/** Says which map the server of this page plays, if it answers. */
function showOwn(health) {
  if (health === null) {
    // It answered late, that it is none.
    ownHost = null;
    buttonOf({ isOwn: true })?.parentElement.remove();
    if (choice?.isOwn) choose(undefined);
    return undefined;
  }
  if (!health) {
    describe({ isOwn: true }, undefined, "It does not answer yet. PLAY asks it again.");
    return undefined;
  }
  ownHost = location.host;
  const about = aboutServer(ownHost, health, list, drawnWithoutAnswer());
  describe({ isOwn: true }, about.map?.title, about.text);
  return about;
}

/** Servers in C++ do not say which map they play; then the address of the page can. */
const drawnWithoutAnswer = () => findMap(list, parameters.get("map")) ?? list[0];

async function askOther() {
  const server = serverHost(element("server").value);
  if (!server) return undefined;
  const note = (text) => describe({ isOther: true }, undefined, text);
  note(`Asking ${server} for its map`);
  // A busy server may take a while, and without its answer the wrong map would be drawn.
  const health = await healthOf(originOf(server, location.protocol), 15000);
  const about = aboutServer(server, health, list, drawnWithoutAnswer());
  if (server === serverHost(element("server").value)) note(about.text);
  return { ...about, server };
}

async function download() {
  const shares = { "asciicker_bg.wasm": 0.8, "game.pack": 0.2 };
  const done = {};
  let movedAt = Date.now();
  const fetchPart = (name, size) =>
    load(name, (part) => {
      done[name] = part * shares[name];
      progress = Math.min(Object.values(done).reduce((a, b) => a + b), 0.99);
      showButton();
    }, size, () => { movedAt = Date.now(); });
  const stopped = "The download has stopped. If it does not go on, refresh the page.";
  const watch = setInterval(() => {
    const { textContent } = element("status");
    if (Date.now() - movedAt > 20000) showStatus(stopped);
    else if (textContent === stopped) showStatus("");
  }, 2000);
  try {
    const [module, wasm, pack] = await Promise.all([
      import(`./asciicker.js?v=${build.version}`),
      fetchPart("asciicker_bg.wasm", build.wasmSize),
      fetchPart("game.pack", build.packSize),
    ]);
    await module.default({ module_or_path: wasm });
    [game, files] = [module, pack];
  } finally {
    clearInterval(watch);
  }
  if (element("status").textContent === stopped) showStatus("");
  progress = 1;
  showButton();
}

async function request(name) {
  const answer = await fetch(`${name}?v=${build.version}`);
  if (!answer.ok) throw new Error(`${name}: ${answer.status} ${answer.statusText}`);
  return answer;
}

/** Bytes of a file of this page. Tells how much of it there is, from 0 to 1. */
async function load(name, onProgress, size, onBytes) {
  const answer = await request(name);
  const decodedSize = size != null;
  size ??= Number(answer.headers.get("Content-Length"));
  return readGameFile(answer, size, onProgress, name === "asciicker_bg.wasm", onBytes, decodedSize);
}

/** What the game calls. */
const page = {
  download: (name, onProgress) => load(name, onProgress),
  chooseMap() {
    isLost = false;
    choose(played);
    showError("");
    showStatus("");
    element("dismiss").textContent = gameState === "menu" ? "Main menu" : "Back to the game";
    element("dismiss").hidden = false;
    showCard(true);
  },
  save(name, content) {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([content]));
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10000);
  },
  measureMotion() {
    return parameters.get("motion") === "1";
  },
  cameraSample(x, y) {
    recordMotion(performance.now(), x, y);
  },
  pointerRatio() {
    return pointerRatio(element("game"), window.devicePixelRatio);
  },
  onState(state, notice) {
    gameState = state;
    if (state === "loading") {
      if (!isRequested) played = undefined;
      isRequested = false;
    }
    if (state !== "menu") return showCard(false);
    if (notice) {
      choose(played);
      isLost = Boolean(played && !played.map);
      showButton();
      element("dismiss").textContent = "Main menu";
      element("dismiss").hidden = false;
      showCard(true);
      showStatus("");
      showError(notice);
    }
  },
};

/** Plays the chosen map alone, or joins the chosen server. */
async function join() {
  showError("");
  showStatus("");
  if (choice.map) return play(undefined, choice.map);
  const { isOwn } = choice;
  if (!isOwn && !serverHost(element("server").value)) {
    element("server").focus();
    return showError("Enter the address of the server.");
  }
  const before = describedMap();
  const asked = choice;
  isAsking = true;
  hasAskedAgain ||= Boolean(isOwn);
  showButton();
  showStatus("Asking the server for its map");
  const about = isOwn ? showOwn(await healthOf("", 15000)) : await askOther();
  isAsking = false;
  showButton();
  showStatus("");
  if (choice !== asked) return undefined; // Something else was chosen meanwhile.
  if (!about) {
    return showError("The server of this page does not answer. Try again, or play alone.");
  }
  if (!about.map) return showError(about.text);
  // Nobody shall end up on another map than the page has said.
  if (before !== describedMap()) return showStatus(`${about.text} Press PLAY to join.`);
  return play(isOwn ? ownHost : about.server, about.map);
}

/** What the page says about the chosen server, but for the number of players. */
function describedMap() {
  const text = buttonOf(choice)?.parentElement.querySelector("small").textContent;
  return text?.replace(/\d+\.$/, "");
}

function play(server, map) {
  const player = playerName(element("player").value);
  const skin = element("skin").value;
  const address = { player, server, skin, map: server ? undefined : shortName(map.map) };
  history.replaceState(null, "", addressWith(location.href, address));
  remember({ name: player, skin });
  played = choice;
  isRequested = true;
  isLost = false;
  showCard(false);
  // The game knows the first one as its own.
  const file = map === list[0] ? undefined : map.map;
  try {
    const memory = memoryForMap(map.map);
    if (memory > reservedMemory) {
      game.reserve_memory(memory);
      reservedMemory = memory;
    }
    if (isStarted) return game.play_again(player, server, file, skin);
    installFrameRecovery();
    isStarted = true;
    game.play(page, files, maps, player, server, file, skin);
  } catch (error) {
    crash(error);
  }
  files = undefined;
}

function listen() {
  element("card").addEventListener("submit", (event) => {
    event.preventDefault();
    if (isBroken) return location.reload();
    if (!element("play").disabled) join();
  });
  element("dismiss").addEventListener("click", () => showCard(false));
  element("show-help").addEventListener("click", () => showHelp(true));
  element("close-help").addEventListener("click", () => showHelp(false));
  addEventListener("error", ({ error }) => isStarted && crash(error));
  addEventListener("unhandledrejection", ({ reason }) => {
    // What the browser refuses is no crash: the game goes on without it.
    if (isStarted && !(reason instanceof DOMException)) crash(reason);
  });

  for (const name of ["keydown", "keyup"]) {
    addEventListener(name, onKey, { capture: true });
  }
  const screen = element("screen");
  for (const name of ["contextmenu", "wheel", "mousedown"]) {
    screen.addEventListener(name, (event) => event.preventDefault(), { passive: false });
  }
  screen.addEventListener("pointerdown", () => element("game").focus());
  keepKeys(element("game"));
  keepMouse(element("game"), screen);
  keepSoundOn();
}

/**
 * Extensions like Vimium take single keys for themselves: `r` would reload the page instead of
 * attacking. They leave them to whatever one can write in, so the game says that one can.
 */
function keepKeys(game) {
  // On a touch screen that could open the keyboard.
  if (!matchMedia("(pointer: fine)").matches) return;
  game.contentEditable = "true";
  game.inputMode = "none";
  game.spellcheck = false;
  game.dataset.gramm = "false";
  for (const name of ["beforeinput", "drop"]) {
    game.addEventListener(name, (event) => event.preventDefault());
  }
  // They also take the focus away with Escape.
  game.addEventListener("blur", () => setTimeout(() => {
    const isPlaying = element("login").hidden && element("help").hidden;
    if (isPlaying && document.hasFocus() && document.activeElement === document.body) game.focus();
  }));
}

function onKey(event) {
  if (event.key === "Escape" && !element("help").hidden) return showHelp(false);
  const canGoBack = !element("login").hidden && !element("dismiss").hidden;
  if (event.key === "Escape" && canGoBack) return showCard(false);
  if (!element("help").hidden || !element("login").hidden) return;
  if (isBrowserKey(event)) event.stopPropagation();
  else event.preventDefault();
}

/** Browsers let sound begin only with a click or a key, and may stop it later. */
function keepSoundOn() {
  const contexts = [];
  const { AudioContext } = window;
  window.AudioContext = class extends AudioContext {
    constructor(...options) {
      super(...options);
      contexts.push(this);
    }
  };
  const resume = () => {
    for (const context of contexts) if (context.state === "suspended") context.resume();
  };
  for (const name of ["pointerdown", "touchend", "keydown"]) {
    addEventListener(name, resume, { capture: true });
  }
}

function showButton() {
  if (isBroken) return;
  const { text, isReady } = playButton({ progress, choice, isLost });
  element("play").textContent = text;
  element("play").disabled = !isReady || isAsking;
}

function showCard(isShown) {
  element("login").hidden = !isShown;
  element("rain").hidden = !isShown || isStarted;
  if (isShown) {
    (buttonOf(choice) ?? element("play")).focus();
  } else {
    stopRain();
    // What was selected in the menu would keep its Copy menu over the game.
    getSelection()?.removeAllRanges();
    element("game").focus();
  }
}

function showHelp(isShown) {
  element("help").hidden = !isShown;
  element(isShown ? "close-help" : "show-help").focus();
}

function showStatus(text) {
  element("status").textContent = text;
  element("status").hidden = !text;
}

function showError(text) {
  element("error").textContent = text;
  element("error").hidden = !text;
}

function crash(error) {
  console.error(error);
  if (!isBroken) fail("The game has crashed. Refresh the page.");
}

function fail(message) {
  isBroken = true;
  showCard(true);
  showStatus("");
  showError(message);
  element("play").textContent = "REFRESH";
  element("play").disabled = false;
}

// Optional local measurements of engine updates. Keep the last moving window
// visible when the player stops. No samples are transmitted.
let motion;
function recordMotion(t, x, y) {
  if (!motion) {
    const label = document.createElement("pre");
    label.style.cssText = "position:fixed;top:12%;left:1%;z-index:9999;background:#000d;color:white;font:14px monospace;pointer-events:none";
    document.body.append(label);
    motion = {label, x, y, t, start:t, gaps:[], steps:[]};
  }
  const m = motion;
  const dt = t - m.t, d = Math.hypot(x-m.x, y-m.y);
  const dx = x-m.x, dy = y-m.y;
  m.x=x; m.y=y; m.t=t;
  if (dt <= 0 || document.hidden) { m.trace = {}; return; }
  transition(m.trace ??= {}, dx, dy, dt);
  m.gaps.push(dt);
  if (d > 0.001) m.steps.push(d);
  if (t-m.start < 1000) return;
  const values = m.steps.sort((a,b)=>a-b);
  if (values.length >= 5) {
    const pick = q => values[Math.floor(q*values.length)].toFixed(2);
    m.last = "moving "+values.length+"  step p10/50/90\n"+pick(.1)+" / "+pick(.5)+" / "+pick(.9)+" units";
  }
  m.label.textContent = Math.round(m.gaps.length*1000/(t-m.start))+" Hz  max "+Math.round(Math.max(...m.gaps))+" ms\n"+(m.last || "Move to measure") + (m.trace.report || "");
  m.start=t; m.gaps=[]; m.steps=[];
}

function installFrameRecovery() {
  // A visible Chrome window can receive just one animation callback a second.
  // Only step in when the display clock stalls on the focused game page.
  // Use the browser's handles so cancelling a frame also cancels its fallback.
  if (window.requestAnimationFrame && window.cancelAnimationFrame) {
    const request = window.requestAnimationFrame.bind(window);
    const cancel = window.cancelAnimationFrame.bind(window);
    const pending = new Map();
    const active = () => document.visibilityState === 'visible' && document.hasFocus();
    let recovering = false;
    let lastRecovery = -Infinity;
    let lastDisplay = -Infinity;
    const arm = (id, task) => {
      if (!active() || task.timer !== null) return;
      // Time spent in the previous update is part of the frame budget.
      // Always yield to input, even when a large terrain update overruns.
      const elapsed = performance.now() - lastRecovery;
      const delay = recovering ? Math.max(4, 1000 / 60 - elapsed) : 80;
      task.timer = setTimeout(() => {
        task.timer = null;
        if (!active() || pending.get(id) !== task) return;
        pending.delete(id);
        cancel(id);
        recovering = true;
        lastRecovery = performance.now();
        task.run(lastRecovery);
      }, delay);
    };
    window.requestAnimationFrame = callback => {
      if (typeof callback !== 'function') return request(callback);
      const task = { timer: null, run: stamp => callback.call(window, stamp) };
      const id = request(stamp => {
        if (pending.get(id) !== task) return;
        pending.delete(id);
        clearTimeout(task.timer);
        // One sporadic native callback each second is not recovery. Wait
        // for two different recent display frames before retiring the timer.
        const now = performance.now();
        if (recovering && stamp > lastDisplay && stamp - lastDisplay < 50) recovering = false;
        lastDisplay = stamp;
        if (recovering) lastRecovery = now;
        // Chrome can resume with a display timestamp older than our timer.
        task.run(Math.max(lastRecovery, stamp));
      });
      pending.set(id, task);
      arm(id, task);
      return id;
    };
    window.cancelAnimationFrame = id => {
      const task = pending.get(id);
      if (task) {
        clearTimeout(task.timer);
        pending.delete(id);
      }
      cancel(id);
    };
    function resync() {
      recovering = false;
      lastDisplay = -Infinity;
      for (const [id, task] of pending) {
        clearTimeout(task.timer);
        task.timer = null;
        arm(id, task);
      }
    }
    window.addEventListener('focus', resync);
    window.addEventListener('blur', resync);
    document.addEventListener('visibilitychange', resync);
  }
}
