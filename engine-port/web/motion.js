// Opt-in rendered-camera diagnostics. Distances are world units per sample.
// Retain the last completed leg while the operator reads the device screen.
export function transition(state, dx, dy, dt) {
  const d = Math.hypot(dx, dy);
  if (d <= .001 && !state.leg) return;
  const leg = state.leg ??= {first:[], tail:[], gap:0, peak:0, still:0, skips:0, frames:0};
  leg.gap = Math.max(leg.gap, dt);
  if (d <= .001) {
    if (++leg.still < 3) return;
    if (leg.frames >= 6 && leg.peak > .05) {
      state.count = (state.count || 0) + 1;
      const reversed = state.prev && state.prev.x*leg.x + state.prev.y*leg.y < 0;
      state.prev = {x:leg.x, y:leg.y};
      const list = a => a.map(v=>v.toFixed(2)).join(" ");
      state.report = "\n#" + state.count + (reversed ? " reverse" : "") +
        " frames " + leg.frames + " gap " + Math.round(leg.gap) + "ms" +
        "\nin  " + list(leg.first) + "\nout " + list(leg.tail) +
        "\npeak " + leg.peak.toFixed(2) + " pauses " + leg.skips;
    }
    state.leg = null;
    return;
  }
  leg.skips += leg.still;
  leg.still = 0;
  leg.frames++;
  leg.x = (leg.x || 0) + dx;
  leg.y = (leg.y || 0) + dy;
  if (leg.first.length < 6) leg.first.push(d);
  if (leg.tail.push(d) > 6) leg.tail.shift();
  leg.peak = Math.max(d, leg.peak);
}
