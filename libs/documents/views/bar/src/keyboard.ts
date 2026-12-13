const APPLE = /Mac|iPhone|iPad/.test(navigator.userAgent);

export function keys(key: string, { shift = false } = {}): string {
  return APPLE ? `${shift ? "⇧" : ""}⌘${key}` : `Ctrl+${shift ? "Shift+" : ""}${key}`;
}

export function composingKey(event: KeyboardEvent): boolean {
  // The first and last IME keydowns can fall outside the composition events.
  return event.isComposing || event.keyCode === 229;
}

export function commandKey(event: KeyboardEvent): boolean {
  return !composingKey(event) && !event.altKey && (APPLE ? event.metaKey : event.ctrlKey);
}
