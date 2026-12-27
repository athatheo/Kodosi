---
name: kodosi-ide
description: "Show a source file, line range, Git diff or commit in the session’s desktop Code pane only when the user explicitly asks to see it. Never open Code for routine investigation, edits, tests or progress updates."
---

# Show code on request

Run `kodosi ide` as a shell command. The provider’s `/ide` command does something else.
Use `kodosi ide` inside the session where the user wants to see code. Code is optional
on desktops. Everyone in the session with Code enabled can see the location you show.
The commands only point to existing work. They do not edit files or change Git.

- `kodosi ide file src/network/retry.ts` opens a file from this checkout.
- `kodosi ide file src/network/retry.ts --lines 16-18` points to those lines. Use
  `--lines 16` for one line. Count from one and include both ends.
- `kodosi ide diff` opens the working changes. Pass a path to choose a file.
- `kodosi ide diff src/network/retry.ts --staged --side old --lines 15` shows
  a removed line in the staged diff. Use `--side new` for the resulting file.
- `kodosi ide commit HEAD` shows a local commit. Add `--path src/network/retry.ts`
  and optionally `--lines 16-18` to point inside its diff.

Check the revision and line numbers before pointing. Choose the smallest useful target.
Opening a file to inspect it yourself, changing it or mentioning it in an answer does
not mean the user asked to see it. Do not follow every edit with another reveal.
For diffs and commits, choose lines within a single visible hunk on the requested side.
Use the file command for lines outside the diff. If the command reports no changes,
check whether the change is staged before choosing another view.

Always include the path and requested line numbers in your reply, plus the revision
or side when relevant. “Sent” confirms that Kodosi received the request. The viewer
may have Code disabled or be busy, so never claim that the person saw it.
