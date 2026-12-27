import type { Bridge, Place, Source } from "../bridge";
import { action, attempt, button, el, explain, icon, nameOf, panel, sheet } from "../ui";
import { say } from "../words";
import type { Surface } from "./surface";

type Current = { path?: string; file?: Source; generation: number };

// Use the side with room for results. Leave the line that prompted the
// lookup visible, including when a short source fits entirely in the pane.
function anchor(card: HTMLElement, surface: Surface, line: number) {
  const row = surface.lineBounds(line);
  const frame = surface.root.getBoundingClientRect();
  if (!row || row.bottom <= frame.top || row.top >= frame.bottom) return;
  const below = frame.bottom - row.bottom;
  const above = row.top - frame.top;
  if (below >= above) card.style.top = `${row.bottom + 5}px`;
  else {
    card.style.top = "auto";
    card.style.bottom = `${frame.bottom - row.top + 5}px`;
  }
  card.style.maxHeight = `${Math.max(108, Math.max(above, below) - 12)}px`;
}

function entry(place: Place, open: () => void, confirmed: boolean) {
  const row = button("", open, confirmed ? "path row confirmed" : "path row");
  const name = nameOf(place.path);
  row.title = place.path + ":" + place.line;
  const body = el("span", "grow");
  if (place.text) body.append(el("span", "cut", place.text));
  // The directory yields space before the file name. Keep the line number.
  const path = el("small", "jump-path");
  path.append(
    el("span", "cut", place.path.slice(0, -name.length)),
    el("span", "cut", name),
    el("span", "", ":" + place.line),
  );
  body.append(path);
  row.append(sheet(), body);
  return row;
}

function failure(foot: HTMLElement, error: unknown, retry: () => void) {
  if (
    !(error instanceof Error) ||
    typeof error.cause !== "string" ||
    (error.message !== "noServer" && error.message !== "serverStart")
  ) {
    foot.textContent = say(explain(error));
    return;
  }
  const message = say(
    error.message === "serverStart"
      ? "{tool} could not start on the session computer. Check its setup and try again."
      : "For exact jumps, install {tool} on the session computer.",
  );
  const help = el("span", "grow", message.replace("{tool}", error.cause));
  if (error.message === "noServer" && error.cause === "TypeScript 7")
    help.append(el("code", "", "npm install -g typescript@7"));
  foot.append(help, action("Retry", retry, "raised"));
}

// A request owns its UI and listeners. Changing the buffer, opening another
// file, choosing a result or pressing Escape also cancels the worker request.
// Someone who reads without language servers gets the names in the checkout
// as a list to choose from, and can ask the server for one jump from there.
export function jumps(
  pipe: Bridge,
  surface: Surface,
  state: () => Current,
  servers: () => boolean,
  open: (place: Place) => Promise<void>,
) {
  let active: AbortController | undefined;
  const cancel = () => active?.abort();
  surface.onToken = (line, column, choice) => {
    cancel();
    const { path, file, generation } = state();
    if (!path || !file || !pipe.ready) return;
    panel.close();
    const text = surface.content;
    const controller = new AbortController();
    active = controller;
    const { signal } = controller;
    const card = el("div", "jump");
    const list = el("div", "results");
    const title = el("strong", "grow cut");
    const status = el("small", "cut", say("Searching…"));
    const head = el("div", "row");
    const foot = el("div", "jump-foot");
    card.setAttribute("role", "dialog");
    card.setAttribute("aria-label", say("Code navigation"));
    list.setAttribute("aria-live", "polite");
    head.append(title, status, icon("close", "Close", cancel));
    let waiting = false,
      reading = false;
    let timer: number | undefined;
    function show() {
      if (card.isConnected || signal.aborted) return;
      if (!reading) anchor(card, surface, line);
      surface.root.after(card);
    }
    signal.onabort = () => {
      clearTimeout(timer);
      card.remove();
      active = undefined;
    };
    const current = () => {
      if (signal.aborted) return false;
      if (generation === state().generation && surface.content === text) return true;
      cancel();
      return false;
    };
    const select = (where: Place) =>
      attempt(async () => {
        if (!current()) return;
        cancel();
        if (where.path === path && surface.editing) surface.goTo(where);
        else await open(where);
      });
    function display(places: Place[], confirmed: boolean) {
      const focused = list.querySelector<HTMLButtonElement>(":focus")?.title;
      const entries = places.map((p) => entry(p, select(p), confirmed));
      list.replaceChildren(...entries);
      if (focused) (entries.find((row) => row.title === focused) ?? entries[0])?.focus();
    }
    // Reading on or switching keyboard focus must not lose the answer or
    // cause an unexpected jump seconds later. Leave a result to choose.
    const keep = () => {
      reading = true;
    };
    const park = () => {
      keep();
      card.removeAttribute("style");
    };
    document.addEventListener("visibilitychange", cancel, { signal });
    window.addEventListener("blur", keep, { signal });
    window.addEventListener("resize", park, { signal });
    surface.root.addEventListener("scroll", park, { signal, passive: true });
    window.addEventListener(
      "pointerdown",
      (e) => {
        if (e.composedPath().includes(card)) keep();
        else cancel();
      },
      { signal, capture: true },
    );
    window.addEventListener("wheel", keep, { signal, passive: true });
    window.addEventListener(
      "keydown",
      (e) => {
        if (e.key === "Escape") {
          // This Escape closes the card and nothing else.
          e.preventDefault();
          e.stopPropagation();
          cancel();
          return;
        }
        if (
          e.isComposing ||
          e.metaKey ||
          e.ctrlKey ||
          e.altKey ||
          !list.childElementCount ||
          !card.isConnected
        )
          return;
        const buttons = Array.from(list.querySelectorAll("button"));
        const at = buttons.findIndex((b) => b === document.activeElement);
        if (e.key === "Enter" && !card.contains(document.activeElement)) buttons[0]?.click();
        else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          keep();
          const i =
            at < 0 ? (e.key === "ArrowDown" ? 0 : -1) : at + (e.key === "ArrowDown" ? 1 : -1);
          buttons[(i + buttons.length) % buttons.length]?.focus();
        } else return;
        e.preventDefault();
        e.stopPropagation();
      },
      { signal, capture: true },
    );

    const start = (implementation: boolean, retry = false, exact = servers()) =>
      attempt(async () => {
        if (!current() || !pipe.ready || waiting) return;
        waiting = true;
        reading = false;
        const actionName = say(implementation ? "Go to implementation" : "Go to definition");
        title.textContent = actionName;
        list.replaceChildren();
        foot.replaceChildren();
        card.classList.remove("jump-menu");
        head.insertBefore(status, head.lastChild);
        card.replaceChildren(head, list, foot);
        // Avoid flashing a picker when the precise answer is already on its way.
        if (!card.isConnected) timer = window.setTimeout(show, 90);
        const preview = (places: Place[]) => {
          if (!current()) return;
          title.textContent = say("Possible matches");
          display(places, false);
        };
        try {
          const { locations, outside } = await pipe.call(
            "jump",
            {
              path,
              line,
              column,
              implementation,
              version: file.version,
              text: text === file.text ? undefined : text,
              retry,
              exact,
            },
            { signal, preview },
          );
          if (!current()) return;
          title.textContent = exact ? actionName : say("Possible matches");
          if (!exact) {
            display(locations, false);
            const none = locations.length ? "" : say("No location found in this folder.");
            foot.append(
              el("span", "grow", none),
              action("Ask the language server", start(implementation, false, true), "raised"),
            );
          } else if (!locations.length) {
            list.replaceChildren();
            foot.textContent = say(
              outside
                ? "The location is outside this folder."
                : "No location found in this folder.",
            );
          } else if (locations.length === 1 && !reading) {
            select(locations[0]!)();
            return;
          } else display(locations, true);
        } catch (error) {
          if (!current()) return;
          failure(foot, error, start(implementation, true, exact));
        } finally {
          waiting = false;
          status.remove();
        }
        show();
      });
    if (choice !== undefined) start(choice)();
    else {
      const definition = action("Go to definition", start(false), "path");
      card.classList.add("jump-menu");
      list.append(definition, action("Go to implementation", start(true), "path"));
      card.append(list);
      show();
      definition.focus({ preventScroll: true });
    }
  };
  return cancel;
}
