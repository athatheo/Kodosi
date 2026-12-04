import { language, say } from "@notes/words";
import { dateOf, later, mondayOf } from "./dates";
import { button, iconButton, make } from "./dom";

interface Hooks {
  picked(day: string): void;
}

interface Mark {
  readonly key: HTMLButtonElement;
  readonly weekday: HTMLSpanElement;
  readonly date: HTMLSpanElement;
}

export class Week {
  readonly root = make("nav", "week");
  private readonly short = new Intl.DateTimeFormat(language(), { weekday: "short" });
  private readonly whole = new Intl.DateTimeFormat(language(), { dateStyle: "full" });
  private readonly before = iconButton("step", "before", say("The week before"));
  private readonly after = iconButton("step", "after", say("The week after"));
  private readonly marks: readonly Mark[] = Array.from({ length: 7 }, () => {
    const mark = {
      key: button("day"),
      weekday: make("span", "weekday"),
      date: make("span", "date"),
    };
    mark.key.append(mark.weekday, mark.date);
    return mark;
  });
  private monday = "";

  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.append(this.before, ...this.marks.map((mark) => mark.key), this.after);
    this.root.addEventListener("click", (event) => {
      const key =
        event.target instanceof Element ? event.target.closest<HTMLElement>("[data-day]") : null;
      if (key?.dataset.day) this.hooks.picked(key.dataset.day);
    });
  }

  draw(picked: string, today: string, about: (day: string) => string | undefined): void {
    const monday = mondayOf(picked);
    this.before.dataset.day = later(picked, -7);
    this.after.dataset.day = later(picked, 7);
    const turned = monday !== this.monday;
    this.monday = monday;
    this.marks.forEach(({ key, weekday, date }, at) => {
      const day = later(monday, at);
      if (turned) {
        const shown = dateOf(day);
        key.dataset.day = day;
        weekday.textContent = this.short.format(shown);
        date.textContent = String(shown.getDate());
        key.setAttribute("aria-label", this.whole.format(shown));
      }
      const line = about(day);
      key.classList.toggle("today", day === today);
      key.classList.toggle("written", line !== undefined);
      if (day === picked) key.setAttribute("aria-current", "date");
      else key.removeAttribute("aria-current");
      if (day !== picked && line) key.title = line;
      else key.removeAttribute("title");
    });
  }
}
