// Rain in characters behind the login, as on the page of the C++ game.

const TITLE = "A S C I I C K E R";
const GRAVITY = 0.08;
const DROPS = 60;
const FRAGMENTS = 100;
const FRAGMENT_LIFE = 14;
const BOLT_LIFE_S = 0.75;
const FRAME_MS = 40;

let request = 0;

export function stopRain() {
  cancelAnimationFrame(request);
  request = 0;
}

export function startRain(canvas) {
  const context = canvas.getContext("2d");
  const between = (low, high) => low + Math.random() * (high - low);
  const pick = (values) => values[Math.floor(Math.random() * values.length)];
  const normal = () =>
    Math.sqrt(-2 * Math.log(1 - Math.random())) * Math.cos(2 * Math.PI * Math.random());

  let cell, columns, rows, ground, title;
  let drops = [];
  let fragments = [];
  let splashes = [];
  let bolts = [];
  let nextBolt = performance.now() / 1000 + between(2, 5);
  let flash = 0;
  let last = 0;

  const isTitle = (row, column) =>
    row === title.row && (TITLE[column - title.column] ?? " ") !== " ";

  function resize() {
    canvas.width = innerWidth;
    canvas.height = innerHeight;
    const size = Math.max(10, Math.min(16, Math.floor(innerWidth / 80)));
    context.font = `${size}px Consolas, Menlo, monospace`;
    context.textBaseline = "top";
    cell = [Math.ceil(context.measureText("M").width), Math.ceil(size * 1.35)];
    columns = Math.floor(canvas.width / cell[0]);
    rows = Math.floor(canvas.height / cell[1]);
    ground = rows - 2;
    title = { row: Math.floor(rows * 0.22), column: Math.floor((columns - TITLE.length) / 2) };
  }

  const newDrop = () => ({
    x: Math.random() * columns,
    y: between(-14, -1),
    vx: Math.max(0, 0.22 + normal() * 0.12),
    vy: between(0.35, 1.8),
  });

  /** From the sky to the ground or the title, with forks. */
  function newBolt(now) {
    const cells = [];
    const inside = (column) => Math.max(1, Math.min(columns - 2, column));
    let column = Math.floor(columns / 8 + (Math.random() * columns * 6) / 8);
    for (let row = 0; row < ground && !isTitle(row, column); row++) {
      cells.push([row, column]);
      if (row > rows / 5 && Math.random() < 0.14) {
        let fork = column + pick([-1, 1]) * pick([3, 4]);
        const end = row + 4 + Math.floor(Math.random() * Math.max(4, (ground - row) / 2));
        for (let below = row + 1; below < Math.min(end, ground); below++) {
          if (fork < 0 || fork >= columns || isTitle(below, fork)) break;
          cells.push([below, fork]);
          fork = inside(fork + pick([-1, -1, 0, 0, 0, 1, 1]));
        }
      }
      column = inside(column + pick([-2, -1, -1, -1, 0, 0, 0, 0, 1, 1, 1, 2]));
    }
    return { cells, start: now };
  }

  function move(now) {
    const falling = [];
    for (const drop of drops) {
      drop.vy += GRAVITY;
      const [x, y] = [drop.x + drop.vx, drop.y + drop.vy];
      if (x < 0 || x >= columns) continue;
      if (Math.floor(y) >= ground) {
        for (let i = pick([3, 4, 5]); i > 0; i--) {
          const vx = pick([-1, 1]) * between(0.4, 2);
          splashes.push({ x: Math.floor(drop.x), vx, life: 3 + Math.floor(Math.random() * 6) });
        }
      } else if (isTitle(Math.floor(y), Math.floor(x))) {
        for (let i = 0; i < 3; i++) {
          const [vx, vy] = [drop.vx * 0.32 + normal() * 0.22, -drop.vy * 0.32 + normal() * 0.18];
          fragments.push({ x: drop.x, y: drop.y, vx, vy, life: FRAGMENT_LIFE });
        }
      } else {
        falling.push(Object.assign(drop, { x, y }));
      }
    }
    while (falling.length < DROPS) falling.push(newDrop());
    drops = falling;

    for (const fragment of fragments) {
      fragment.vy += GRAVITY * 1.3;
      fragment.x += fragment.vx;
      fragment.y += fragment.vy;
      fragment.life--;
    }
    fragments = fragments.filter(({ y, life }) => life > 0 && y < ground).slice(-FRAGMENTS);
    for (const splash of splashes) {
      splash.x += splash.vx;
      splash.life--;
    }
    splashes = splashes.filter(({ life }) => life > 0);

    flash = Math.max(0, flash - 1);
    bolts = bolts.filter(({ start }) => now - start < BOLT_LIFE_S);
    if (now >= nextBolt) {
      bolts.push(newBolt(now));
      nextBolt = now + between(6, 14);
      flash = 1;
    }
  }

  function draw(now) {
    context.fillStyle = flash ? "#111118" : "#000";
    context.fillRect(0, 0, canvas.width, canvas.height);
    // Later characters replace earlier ones.
    const cells = new Map();
    const put = (row, column, character, color) => {
      [row, column] = [Math.floor(row), Math.floor(column)];
      if (row >= 0 && row < rows && column >= 0 && column < columns) {
        cells.set(row * columns + column, [character, color]);
      }
    };
    for (let column = 0; column < columns; column++) put(ground, column, "_", "#444");
    for (const { x, y, vx } of drops) put(y, x, vx > 0.18 ? "\\" : "|", "#556677");
    for (const { x, life } of splashes) put(ground, x, life > 4 ? "'" : ".", "#667788");
    for (const { x, y, life } of fragments) {
      const part = life / FRAGMENT_LIFE;
      if (part > 0.65) put(y, x, "*", "#aabbdd");
      else if (part > 0.14) put(y, x, ".", part > 0.35 ? "#8899bb" : "#667799");
    }
    for (const { cells: struck, start } of bolts) {
      const part = (now - start) / BOLT_LIFE_S;
      const look = part < 0.25 ? ["#", "#fff"] : part < 0.55 ? ["+", "#ccddff"] : ["*", "#8899cc"];
      for (const [row, column] of struck) put(row, column, ...look);
    }
    for (let i = 0; i < TITLE.length; i++) put(title.row, title.column + i, TITLE[i], "#da1e28");
    for (const [index, [character, color]] of cells) {
      context.fillStyle = color;
      const [row, column] = [Math.floor(index / columns), index % columns];
      context.fillText(character, column * cell[0], row * cell[1]);
    }
  }

  function frame(time) {
    request = requestAnimationFrame(frame);
    if (time - last < FRAME_MS) return;
    last = time;
    move(time / 1000);
    draw(time / 1000);
  }

  resize();
  addEventListener("resize", () => request && resize());
  drops = Array.from({ length: DROPS / 3 }, newDrop);
  request = requestAnimationFrame(frame);
}
