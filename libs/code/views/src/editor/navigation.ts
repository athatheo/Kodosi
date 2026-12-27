import type { Bridge } from "../bridge";
import { action, attempt, button, el, icon, modal, panel, report } from "../ui";
import { say } from "../words";
import type { Surface } from "./surface";

// Navigation is deliberately on demand. A reply is only useful for the
// generation and buffer the person invoked it from.
export function navigation(
  pipe: Bridge,
  surface: Surface,
  state: () => { path?: string; text: string; generation: number },
  open: (path: string, line?: number) => Promise<void>,
) {
  function find() {
    const field = el("input");
    field.placeholder = say("Find in file");
    document.getElementById("find")?.remove();
    const bar = el("div");
    bar.id = "find";
    let next: number | undefined;
    const run = (delta: number) => {
      if (!field.value) return;
      next = next === undefined ? (delta > 0 ? 0 : -1) : next + delta;
      surface.find(field.value, next);
    };
    field.oninput = () => {
      next = undefined;
    };
    field.onkeydown = (e) => {
      if (e.key === "Enter") run(e.shiftKey ? -1 : 1);
    };
    bar.append(
      field,
      action("Previous", () => run(-1)),
      action("Next", () => run(1)),
      icon("close", "Close search", () => bar.remove()),
    );
    document.querySelector("header")!.after(bar);
    field.focus();
  }
  function quick() {
    const field = el("input"),
      results = el("div", "results");
    field.placeholder = say("Search files");
    let timer: number | undefined;
    let openFirst = false;
    field.oninput = () => {
      clearTimeout(timer);
      openFirst = false;
      results.replaceChildren();
      const query = field.value;
      if (!query.trim()) return;
      timer = window.setTimeout(
        attempt(async () => {
          if (!field.isConnected) return;
          const answer = await pipe.call("search", { query });
          if (field.value !== query || !field.isConnected) return;
          results.replaceChildren(
            ...answer.paths.map((path) =>
              button(
                path,
                attempt(() => open(path)),
                "path",
              ),
            ),
          );
          if (openFirst) results.querySelector("button")?.click();
          if (!answer.paths.length) results.append(el("p", "quiet", say("No matches")));
          if (answer.truncated) results.append(el("small", "", say("The list is incomplete.")));
        }),
        160,
      );
    };
    field.onkeydown = (e) => {
      if (e.key !== "Enter" || e.isComposing) return;
      const first = results.querySelector("button");
      if (first) first.click();
      else openFirst = true;
    };
    modal("Go to file", [field, results]);
    field.focus();
  }
  surface.onToken = (line, column, choice) => {
    const { path, generation: token } = state();
    async function jump(implementation: boolean) {
      if (!path || token !== state().generation || !pipe.ready) return;
      panel.close();
      report("Loading…");
      try {
        const { text } = state();
        const { locations } = await pipe.call("jump", {
          path,
          line,
          column,
          implementation,
          text,
        });
        if (token !== state().generation) return;
        if (text !== state().text) {
          report();
          return;
        }
        report();
        const openAt = (where: (typeof locations)[number]) => open(where.path, where.line);
        if (!locations.length) report("No location found in this folder.");
        else if (locations.length === 1) await openAt(locations[0]!);
        else
          modal(
            "Code navigation",
            locations.map((place) =>
              button(
                place.path + ":" + place.line,
                attempt(() => openAt(place)),
                "path",
              ),
            ),
          );
      } catch (error) {
        if (token !== state().generation) return;
        report();
        if (
          error instanceof Error &&
          (error.message === "noServer" || error.message === "serverStart") &&
          typeof error.cause === "string"
        ) {
          modal(
            "Code navigation",
            [
              el(
                "p",
                "",
                say(
                  error.message === "serverStart"
                    ? "{tool} could not start on the session computer. Check its setup and try again."
                    : "To jump to code, install {tool} on the session computer and make it available in the shell.",
                ).replace("{tool}", error.cause),
              ),
            ],
            [
              action(
                "Retry",
                attempt(() => jump(implementation)),
                "raised",
              ),
            ],
          );
        } else throw error;
      }
    }
    if (choice !== undefined) {
      attempt(() => jump(choice))();
      return;
    }
    modal(
      "Code navigation",
      [],
      [
        action(
          "Go to definition",
          attempt(() => jump(false)),
        ),
        action(
          "Go to implementation",
          attempt(() => jump(true)),
        ),
      ],
    );
  };
  return { find, quick };
}
