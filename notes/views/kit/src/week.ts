// The week row under a day: seven day buttons, with steps to the previous and next week.

import { language, say } from "@notes/words";
import { dateOf, later, mondayOf } from "./dates";
import { button, iconButton, make } from "./dom";

interface Hooks {
  picked(day: string): void;
}

export class Week {
  readonly root = make("nav", "week");
  private readonly short = new Intl.DateTimeFormat(language(), { weekday: "short" });
  private readonly whole = new Intl.DateTimeFormat(language(), { dateStyle: "full" });

  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.addEventListener("click", (event) => {
      const key =
        event.target instanceof Element ? event.target.closest<HTMLElement>("[data-day]") : null;
      if (key?.dataset.day) this.hooks.picked(key.dataset.day);
    });
  }

  /** `about` returns the first line of a day that has content, or `undefined` for an empty day. */
  draw(picked: string, today: string, about: (day: string) => string | undefined): void {
    const monday = mondayOf(picked);
    const step = (days: number, name: "before" | "after", text: string) => {
      const key = iconButton("step", name, text);
      key.dataset.day = later(picked, days);
      return key;
    };
    const marks = Array.from({ length: 7 }, (_, at) => {
      const day = later(monday, at);
      const date = dateOf(day);
      const line = about(day);
      const mark = button("day");
      mark.dataset.day = day;
      mark.append(
        make("span", "weekday", this.short.format(date)),
        make("span", "date", String(date.getDate())),
      );
      mark.classList.toggle("today", day === today);
      mark.classList.toggle("written", line !== undefined);
      mark.setAttribute("aria-label", this.whole.format(date));
      if (day === picked) mark.setAttribute("aria-current", "date");
      else if (line) mark.title = line;
      return mark;
    });
    this.root.replaceChildren(
      step(-7, "before", say("The week before")),
      ...marks,
      step(7, "after", say("The week after")),
    );
  }
}
