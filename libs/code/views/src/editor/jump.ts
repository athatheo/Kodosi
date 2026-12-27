import type { Bridge, Place, Source } from "../bridge";
import { action, attempt, button, el, explain, icon, modal, nameOf, panel, sheet } from "../ui";
import { say } from "../words";
import type { Surface } from "./surface";

type Current = { path?: string; file?: Source; generation: number };

// The palette belongs to one gesture and one revision. It never grabs the
// keyboard while waiting or displaces the source, draft warning or Find bar.
export function jumps(
  pipe: Bridge,
  surface: Surface,
  state: () => Current,
  open: (place: Place) => Promise<void>,
) {
  let active: AbortController | undefined;
  const cancel = () => active?.abort();
  surface.onToken = (line, column, choice) => {
    cancel();
    const { path, file, generation } = state();
    if (!path || !file) return;
    async function jump(implementation: boolean, retry = false) {
      if (!file || !path || generation !== state().generation || !pipe.ready) return;
      panel.close();
      cancel();
      const text = surface.content;
      const title = implementation ? "Go to implementation" : "Go to definition";
      const controller = new AbortController();
      active = controller;
      const { signal } = controller;
      const card = el("div", "jump");
      const head = el("div", "row"),
        label = el("strong", "grow cut", say(title)),
        status = el("small", "cut", say("Searching…"));
      head.append(label, status, icon("close", "Close", cancel));
      const list = el("div", "results");
      const foot = el("div", "jump-foot");
      card.setAttribute("role", "dialog");
      card.setAttribute("aria-label", say(title));
      list.setAttribute("aria-live", "polite");
      card.append(head, list, foot);
      const show = () => {
        if (card.isConnected) return;
        const row = surface.lineBounds(line);
        const frame = surface.root.getBoundingClientRect();
        if (row && row.bottom > frame.top && row.top < frame.bottom) {
          const below = frame.bottom - row.bottom;
          const above = row.top - frame.top;
          if (below >= above) card.style.top = `${row.bottom + 5}px`;
          else {
            card.style.top = "auto";
            card.style.bottom = `${frame.bottom - row.top + 5}px`;
          }
          card.style.maxHeight = `${Math.max(108, Math.max(above, below) - 12)}px`;
        }
        surface.root.after(card);
      };
      // Do not flash a picker if a precise result is already on its way.
      const timer = setTimeout(show, 90);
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
      const select = (place: Place) =>
        attempt(async () => {
          if (!current()) return;
          cancel();
          if (place.path === path && surface.editing) surface.goTo(place);
          else await open(place);
        });
      const entries = (places: Place[]) =>
        places.map((place) => {
          const row = button("", select(place), "path row");
          row.title = place.path + ":" + place.line;
          const body = el("span", "grow");
          const file = nameOf(place.path) + ":" + place.line;
          body.append(el("span", "cut", place.text || file));
          body.append(el("small", "cut", place.text ? row.title : place.path));
          row.append(sheet(place.path), body);
          return row;
        });
      let choosing = false;
      const outside = (e: Event) => {
        if (!e.composedPath().includes(card)) cancel();
        else choosing = true;
      };
      for (const event of ["pointerdown", "wheel"])
        window.addEventListener(event, outside, { signal, capture: true, passive: true });
      document.addEventListener("visibilitychange", cancel, { signal });
      window.addEventListener("blur", cancel, { signal });
      window.addEventListener("resize", cancel, { signal });
      window.addEventListener(
        "keydown",
        (e) => {
          if (e.key === "Escape") {
            e.preventDefault();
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
            choosing = true;
            const i =
              at < 0 ? (e.key === "ArrowDown" ? 0 : -1) : at + (e.key === "ArrowDown" ? 1 : -1);
            buttons[(i + buttons.length) % buttons.length]?.focus();
          } else return;
          e.preventDefault();
          e.stopPropagation();
        },
        { signal, capture: true },
      );
      const preview = (places: Place[]) => {
        if (!current()) return;
        label.textContent = say("Possible matches");
        list.replaceChildren(...entries(places));
      };
      try {
        const { locations } = await pipe.call(
          "jump",
          {
            path,
            line,
            column,
            implementation,
            version: file.version,
            text: text === file.text ? undefined : text,
            retry,
          },
          { signal, preview },
        );
        if (!current()) return;
        status.remove();
        if (!locations.length) {
          if (!list.childElementCount) foot.textContent = say("No location found in this folder.");
        } else if (choosing && list.childElementCount) {
          // A result must not move out from under a pointer or keyboard selection.
          for (const item of entries(locations)) {
            const seen = Array.from(list.children).find(
              (row) => row.getAttribute("title") === item.title,
            );
            if (!seen) list.append(item);
            (seen ?? item).classList.add("confirmed");
          }
        } else if (locations.length === 1) {
          select(locations[0]!)();
          return;
        } else {
          label.textContent = say(title);
          list.replaceChildren(...entries(locations));
        }
      } catch (error) {
        if (!current()) return;
        status.remove();
        if (
          error instanceof Error &&
          (error.message === "noServer" || error.message === "serverStart") &&
          typeof error.cause === "string"
        ) {
          const message = say(
            error.message === "serverStart"
              ? "{tool} could not start on the session computer. Check its setup and try again."
              : "For exact jumps, install {tool} on the session computer.",
          ).replace("{tool}", error.cause);
          foot.append(
            el("span", "grow", message),
            action(
              "Retry",
              attempt(() => jump(implementation, true)),
              "raised",
            ),
          );
        } else foot.textContent = say(explain(error));
      }
      show();
    }
    const start = (implementation: boolean) => attempt(() => jump(implementation));
    if (choice !== undefined) start(choice)();
    else
      modal(
        "Code navigation",
        [],
        [action("Go to definition", start(false)), action("Go to implementation", start(true))],
      );
  };
  return cancel;
}
