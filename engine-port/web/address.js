// What the address of the page and the fields say.

const MAX_NAME = 30;

export function playerName(text) {
  return [...(text ?? "").trim()].slice(0, MAX_NAME).join("") || "player";
}

/** One of `skins`; the first for what the server does not know either. */
export function skinName(text, skins) {
  const name = (text ?? "").trim().toLowerCase();
  return skins.includes(name) ? name : skins[0];
}

/** Host and port of a server; the game completes the rest. */
export function serverHost(text) {
  return (text ?? "").trim().replace(/^wss?:\/\//i, "").replace(/[/?#].*$/, "") || undefined;
}

/** Where to ask a server something from a page with this protocol, as the game connects to it. */
export function originOf(server, protocol) {
  const isHere = /^(localhost|127\.0\.0\.1)(:|$)/.test(server);
  return `${protocol === "https:" && !isHere ? "https:" : "http:"}//${server}`;
}

/**
 * What the game server at `origin` tells about itself. Null if there is none, undefined if it cannot
 * be told, because nothing answers in time or a proxy cannot reach it.
 */
export async function healthOf(origin, limit, ask = fetch) {
  try {
    const answer = await ask(`${origin}/health`, { signal: AbortSignal.timeout(limit) });
    const text = await answer.text();
    if (text.includes('"process_alive"')) return JSON.parse(text);
    return answer.status < 500 ? null : undefined;
  } catch {
    return undefined;
  }
}

/** The address of the page with what is played, to come back to. Servers choose their map. */
export function addressWith(address, { player, server, map, skin }) {
  const url = new URL(address);
  url.searchParams.set("player", player);
  url.searchParams.set("skin", skin);
  for (const [name, value] of Object.entries({ server, map })) {
    if (value) url.searchParams.set(name, value);
    else url.searchParams.delete(name);
  }
  return url.href;
}

/** Keys that stay with the browser: full screen and its zoom. */
export function isBrowserKey({ code, key, ctrlKey }) {
  return code === "F11" || (ctrlKey && ["-", "+", "=", "0"].includes(key));
}
