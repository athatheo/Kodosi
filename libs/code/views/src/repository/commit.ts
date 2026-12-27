import type { Status } from "../bridge";
import { action, attempt, el, explain, modal, panel, report } from "../ui";
import { say } from "../words";

// The dialog can be dismissed while a hook runs. Its eventual result must
// never close a newer dialog or switch files after the person navigated.
export class CommitDialog {
  private message = "";
  running = false;
  uncertain = false;

  show(
    status: Status,
    run: (index: string, message: string) => Promise<Status>,
    finish: (result: Status | undefined, follow: boolean) => Promise<void>,
  ) {
    if (this.running || status.committing) return;
    if (status.files.some((f) => f.unstaged === "U")) {
      report("Resolve conflicts before committing.");
      return;
    }
    if (!status.index || status.truncated) {
      report("Too many changes to commit safely.");
      return;
    }
    const paths = status.files.filter((f) => f.staged).map((f) => el("div", "filename", f.path));
    if (!paths.length) {
      report("No changes");
      return;
    }
    const entry = el("textarea");
    entry.placeholder = say("Commit message");
    entry.maxLength = 2000;
    const list = el("div", "results");
    list.append(...paths);
    entry.value = this.message;
    const problem = el("pre", "error");
    problem.hidden = true;
    const submit = action(
      "Commit staged",
      attempt(async () => {
        const message = entry.value.trim();
        if (!message || this.running) return;
        this.running = true;
        this.uncertain = false;
        submit.disabled = true;
        entry.readOnly = true;
        problem.hidden = true;
        submit.textContent = say("Committing changes…");
        let result: Status | undefined;
        try {
          result = await run(status.index, message);
          this.message = "";
        } catch (error) {
          this.uncertain = error instanceof Error && error.message === "offline";
          const detail =
            error instanceof Error && typeof error.cause === "string" ? error.cause : "";
          const reason = this.uncertain
            ? "The commit result is unknown. Check Git before trying again."
            : explain(error);
          problem.textContent = [say(reason), detail].filter(Boolean).join("\n");
          problem.hidden = false;
          submit.textContent = say("Commit staged");
          entry.readOnly = false;
          // A hook rejection permits correcting the message. An uncertain
          // result or changed index requires reviewing Git again.
          submit.disabled = !(error instanceof Error && error.message === "git");
        } finally {
          this.running = false;
        }
        const here = panel.open && panel.contains(entry);
        if (result && here) panel.close();
        if (!here && !this.uncertain) report(result ? "Changes committed" : "Commit failed");
        await finish(result, here);
      }),
      "primary",
    );
    submit.disabled = !entry.value.trim();
    entry.oninput = () => {
      this.message = entry.value;
      if (problem.hidden) submit.disabled = !this.message.trim();
    };
    modal(
      "Commit",
      [el("p", "", say("All staged files will go into this commit.")), list, entry, problem],
      [submit],
    );
    entry.focus();
  }
}
