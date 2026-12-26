/**
 * In first person the game takes the mouse. Browsers refuse that to a window in the background
 * and for a second after Escape, which also gives the mouse back; then a click takes it.
 */
export function keepMouse(game, screen) {
  let isWanted = false;
  const release = () => Document.prototype.exitPointerLock.call(document);
  const take = async () => {
    try {
      await Element.prototype.requestPointerLock.call(game);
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
  screen.addEventListener("pointerdown", () => {
    if (isWanted && !document.pointerLockElement) take();
  });
}
