// Taps of several fingers at once. Apps made for a pencil undo with a tap of two fingers and redo with three.

/** How soon the fingers lift, and how far they may slide, for a touch to count as a tap. */
const TAP_MILLIS = 400;
const TAP_STRAY = 12;

/** Calls `tapped` with the number of fingers of each tap of two fingers or more. */
export function listenForTaps(tapped: (fingers: number) => void): void {
  const down = new Map<number, { readonly x: number; readonly y: number }>();
  let fingers = 0;
  let since = 0;
  let spoiled = false;
  const options = { capture: true, passive: true };
  document.addEventListener(
    "pointerdown",
    (event) => {
      if (event.pointerType !== "touch") return;
      if (!down.size) [fingers, since, spoiled] = [0, event.timeStamp, false];
      down.set(event.pointerId, { x: event.clientX, y: event.clientY });
      fingers = Math.max(fingers, down.size);
    },
    options,
  );
  document.addEventListener(
    "pointermove",
    (event) => {
      const from = down.get(event.pointerId);
      if (from && Math.hypot(event.clientX - from.x, event.clientY - from.y) > TAP_STRAY)
        spoiled = true;
    },
    options,
  );
  // A finger that scrolls or rests on the page ends with `pointercancel` instead of `pointerup`.
  const lift = (event: PointerEvent) => {
    if (!down.delete(event.pointerId)) return;
    if (event.type !== "pointerup") spoiled = true;
    if (down.size || spoiled || fingers < 2 || event.timeStamp - since > TAP_MILLIS) return;
    tapped(fingers);
  };
  document.addEventListener("pointerup", lift, options);
  document.addEventListener("pointercancel", lift, options);
}
