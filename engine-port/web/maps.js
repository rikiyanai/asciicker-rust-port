// Which map and which server are chosen. The page around it shows them.

/** Short name of a map of the list, for the address of the page: `numabe/big_map.a3d`. */
export function shortName(map) {
  return map.replace(/^assets\//, "").replace(/^a3d\//, "");
}

/** Requested worlds in menu order. Match full paths to keep unrelated maps distinct. */
export function featuredMaps(list) {
  const paths = ["a3d/featured/game_map_y8.a3d", "a3d/featured/sbu_work.a3d", "a3d/numabe_town/output.a3d", "a3d/sculpture_garden.a3d"];
  return paths.flatMap((path) => list.filter(({ map }) => map === `assets/${path}`));
}

export function memoryForMap(map) {
  return map === "assets/a3d/numabe_town/output.a3d" ? 266 : 140;
}

/** The map that a name means: a whole path, a short name, or only the last part of either. */
export function findMap(list, name) {
  if (!name) return undefined;
  return (
    list.find(({ map }) => map === name || shortName(map) === name) ??
    list.find(({ map }) => map.endsWith(`/${name}`))
  );
}

/**
 * What the address of the page asks for: `{ server }`, `{ map }`, `{ missing }` if there is no such
 * map, or undefined for a choice by the player. A server decides about its map, so it goes first.
 */
export function wantedBy({ server, map }, list) {
  if (server) return { server };
  if (!map) return undefined;
  const found = findMap(list, map);
  return found ? { map: found } : { missing: map };
}

/**
 * What to tell about a server before somebody joins it, and the map to draw. `health` is as from
 * `healthOf`. `fallback` is drawn if the server does not say which map it plays: those in C++ do
 * not. Without a `map` nobody can join from this page.
 */
export function aboutServer(server, health, list, fallback) {
  if (!health?.map) {
    const text = `${server} does not say which map it plays. This page draws ${fallback.title}.`;
    return { text, map: fallback };
  }
  const map = findMap(list, health.map);
  if (!map) {
    const name = shortName(health.map);
    return { text: `${server} plays on ${name}, which this page does not have.`, map };
  }
  const players = health.connected_players ?? 0;
  const text = `${server} plays on ${map.title}. The server decides that. In the game now: ${players}.`;
  return { text, map };
}

/** The label of the large button, and whether it can be pressed. */
export function playButton({ progress, choice, isLost }) {
  if (!choice) return { text: "CHOOSE A MAP", isReady: false };
  if (progress < 1) return { text: `LOADING ${Math.floor(progress * 100)} %`, isReady: false };
  return { text: isLost ? "RECONNECT" : "PLAY", isReady: true };
}
