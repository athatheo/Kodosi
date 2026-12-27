import type { Bridge } from "../bridge";
import { action, attempt, button, el, icon, modal } from "../ui";
import { say } from "../words";
import type { Surface } from "./surface";

export function navigation(pipe: Bridge, surface: Surface, open: (path: string) => Promise<void>) {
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
  return { find, quick };
}
