// The page around the game: name and server, download, sound, keys and errors.

import {
  addressWith, isBrowserKey, originOf, playerName, serverHost, skinName,
} from "./address.js";
import { startRain, stopRain } from "./rain.js";

const SETTINGS = "asciicker.json"; // Of the game, which reads it when it starts.

const element = (id) => document.getElementById(id);
const parameters = new URLSearchParams(location.search);
let game; // The module of the game, once it is downloaded.
let files; // The files that every game needs.
let maps; // The list of maps, as the game takes it.
const packs = new Map(); // Of maps, by name.
let build;
let isStarted = false;
let isBroken = false;
/** Where the last game was played; undefined for alone. */
let lastServer;

export async function start(info) {
  build = info;
  startRain(element("rain"));
  const remembered = settings();
  element("player").value = parameters.get("player") ?? remembered.name ?? "";
  const skin = parameters.get("skin") ?? remembered.skin;
  element("skin").value = skinName(skin, [...element("skin").options].map(({ value }) => value));
  element("server").value = serverHost(parameters.get("server")) ?? "";
  listen();
  if (!document.createElement("canvas").getContext("webgl2")) {
    return fail("This browser shows no WebGL 2, which the game needs.");
  }
  const ownServer = findOwnServer();
  try {
    await download(ownServer);
  } catch (error) {
    return fail(`The game cannot be downloaded: ${error.message}. Refresh the page.`);
  }
  showStatus("");
  element("play").textContent = "PLAY";
  element("play").disabled = false;
  element("alone").disabled = false;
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

/** If the game server hands out this page or is behind the same proxy, play there. */
async function findOwnServer() {
  try {
    const answer = await fetch("/health", { signal: AbortSignal.timeout(5000) });
    const health = answer.ok && (await answer.json());
    if (health && !element("server").value) element("server").placeholder = location.host;
    return health?.map;
  } catch {
    // No server here.
  }
}

/** The map that is played on a server, if it tells; those in C++ do not. */
async function mapOn(server) {
  try {
    const url = `${originOf(server, location.protocol)}/health`;
    // A busy server may take a while, and without its answer the wrong map would be drawn.
    const answer = await fetch(url, { signal: AbortSignal.timeout(15000) });
    return (await answer.json()).map;
  } catch {
    // Joining will tell what is wrong.
  }
}

async function download(ownServer) {
  maps = await (await request("maps.json")).text();
  const ownMap = await ownServer;
  const wanted = (!element("server").value && ownMap) || parameters.get("map");
  const map = JSON.parse(maps).find(({ map }) => !wanted || `/${map}`.endsWith(`/${wanted}`));
  const shares = { "asciicker_bg.wasm": 0.7, "game.pack": 0.2 };
  if (map) shares[map.pack] = 0.1;
  const done = {};
  const fetchPart = (name, size) =>
    load(name, (part) => {
      done[name] = part * shares[name];
      const sum = Object.values(done).reduce((a, b) => a + b);
      showStatus(`Loading ${Math.floor(sum * 100)} %`);
    }, size);
  if (map) packs.set(map.pack, fetchPart(map.pack));
  const [module, wasm, pack] = await Promise.all([
    import(`./asciicker.js?v=${build.version}`),
    fetchPart("asciicker_bg.wasm", build.wasmSize),
    fetchPart("game.pack"),
    packs.get(map?.pack),
  ]);
  await module.default({ module_or_path: wasm });
  [game, files] = [module, pack];
}

async function request(name) {
  const answer = await fetch(`${name}?v=${build.version}`);
  if (!answer.ok) throw new Error(`${name}: ${answer.status} ${answer.statusText}`);
  return answer;
}

/** Bytes of a file of this page. Tells how much of it there is, from 0 to 1. */
async function load(name, onProgress, size) {
  const answer = await request(name);
  size ??= Number(answer.headers.get("Content-Length"));
  const chunks = [];
  let done = 0;
  for (const reader = answer.body.getReader(); ; ) {
    const { value } = await reader.read();
    if (!value) break;
    chunks.push(value);
    done += value.length;
    if (size) onProgress(Math.min(done / size, 1));
  }
  onProgress(1);
  return new Uint8Array(await new Blob(chunks).arrayBuffer());
}

/** What the game calls. */
const page = {
  async download(name, onProgress) {
    const pack = packs.get(name) ?? load(name, onProgress);
    packs.delete(name);
    return pack;
  },
  save(name, content) {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([content]));
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10000);
  },
  onState(state, notice) {
    if (state !== "menu") return showLogin(false);
    if (notice) {
      element("play").textContent = lastServer ? "RECONNECT" : "PLAY";
      element("dismiss").hidden = false;
      showLogin(true);
      showError(notice);
    }
  },
};

async function play(server) {
  const player = playerName(element("player").value);
  const skin = element("skin").value;
  history.replaceState(null, "", addressWith(location.href, { player, server, skin }));
  remember({ name: player, skin });
  lastServer = server;
  showError("");
  // Everybody has to be on the map of the server.
  element("play").disabled = true;
  const map = (server && (await mapOn(server))) || parameters.get("map") || undefined;
  element("play").disabled = false;
  showLogin(false);
  if (isStarted) return game.play_again(player, server, map, skin);
  isStarted = true;
  try {
    game.play(page, files, maps, player, server, map, skin);
  } catch (error) {
    crash(error);
  }
  files = undefined;
}

function listen() {
  element("card").addEventListener("submit", (event) => {
    event.preventDefault();
    if (isBroken) return location.reload();
    const { value, placeholder } = element("server");
    const own = placeholder === location.host ? location.host : undefined;
    if (!element("play").disabled) play(serverHost(value) ?? own);
  });
  element("alone").addEventListener("click", () => play(undefined));
  element("dismiss").addEventListener("click", () => showLogin(false));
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
  if (!element("help").hidden || !element("login").hidden) return;
  if (isBrowserKey(event)) event.stopPropagation();
  else event.preventDefault();
}

/**
 * In first person the game takes the mouse. Browsers refuse that to a window in the background
 * and for a second after Escape, which also gives the mouse back; then a click takes it.
 */
function keepMouse(game, screen) {
  let isWanted = false;
  const take = async () => {
    try {
      await Element.prototype.requestPointerLock.call(game);
    } catch {
      // Refused, until the next click.
    }
  };
  game.requestPointerLock = () => {
    isWanted = true;
    return take();
  };
  document.exitPointerLock = () => {
    isWanted = false;
    Document.prototype.exitPointerLock.call(document);
  };
  screen.addEventListener("pointerdown", () => {
    if (isWanted && !document.pointerLockElement) take();
  });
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

function showLogin(isShown) {
  element("login").hidden = !isShown;
  element("rain").hidden = !isShown || isStarted;
  if (isShown) {
    element("player").focus();
  } else {
    stopRain();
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
  showLogin(true);
  showStatus("");
  showError(message);
  element("play").textContent = "REFRESH";
  element("play").disabled = false;
  element("alone").disabled = true;
}
