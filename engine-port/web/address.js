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

/** The address of the page with what is played, to come back to. */
export function addressWith(address, { player, server, skin }) {
  const url = new URL(address);
  url.searchParams.set("player", player);
  url.searchParams.set("skin", skin);
  if (server) url.searchParams.set("server", server);
  else url.searchParams.delete("server");
  return url.href;
}

/** Keys that stay with the browser: full screen and its zoom. */
export function isBrowserKey({ code, key, ctrlKey }) {
  return code === "F11" || (ctrlKey && ["-", "+", "=", "0"].includes(key));
}
