/**
 * In first person the game takes the mouse. Browsers refuse that to a window in the background
 * and for a second after Escape, which also gives the mouse back; then a click takes it.
 */
export function keepMouse(game, screen) {
  let isWanted = false;
  const release = () => {
    if (document.pointerLockElement === game) Document.prototype.exitPointerLock.call(document);
  };
  const take = async () => {
    if (document.pointerLockElement || document.hidden || !document.hasFocus()) return;
    try {
      await Element.prototype.requestPointerLock?.call(game);
    } catch {
      return; // Refused, until the next click.
    }
    if (!isWanted) release(); // First person ended before the browser answered.
  };
  game.requestPointerLock = () => {
    isWanted = true;
    return take();
  };
  document.exitPointerLock = () => {
    isWanted = false;
    release();
  };
  // Some browsers signal a late grant only by this event, without returning a promise.
  document.addEventListener("pointerlockchange", () => {
    if (!isWanted) release();
  });
  screen.addEventListener("pointerdown", () => {
    if (isWanted) take();
  });
}

// A resized backing surface can use a different pixel density from the page.
// Winit already multiplied the CSS input by devicePixelRatio.
export function pointerRatio(canvas, density) {
  const width = canvas.getBoundingClientRect().width * density;
  return width > 0 && canvas.width > 0 ? canvas.width / width : 1;
}
