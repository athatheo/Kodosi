---
name: kodosi-ide
description: "Display only. Use only when the user explicitly asks to see a file, specific lines or text, a diff or a commit in the Kodosi IDE. Do not use this skill to inspect, write, edit, save, stage or commit code."
---

# Show the user a place in the IDE

The IDE is the Code section of a session's canvas on the person's desktop. You have this
manual because they turned it on.

Use `kodosi ide` in the requested session only when the person asks to see something.
A request to fix, explain, investigate or review code on its own does not ask you to open
the IDE. Do not follow routine work with a reveal. Leave editing and Git actions to
the person using it.

Choose the smallest view that answers the request.

- `kodosi ide open` brings the IDE into view and keeps the person's place.
- `kodosi ide file src/retry.ts` displays the file.
- `kodosi ide file src/retry.ts --lines 16` points to one line. Use `--lines 16-18`
  for a range. Line numbers start at one and include both ends.
- `kodosi ide file src/retry.ts --text 'Please try again.'` points to exact text
  on one line. Add `--lines 16` to distinguish repeated text.
- `kodosi ide diff` displays working changes. Add a path to show a single file.
  `kodosi ide diff src/retry.ts --staged --side old --lines 15` shows the removed line.
- `kodosi ide commit HEAD` displays an existing commit. Add `--path src/retry.ts`
  to focus its diff. A line range must fit one visible hunk on the chosen side.

This is a display request for the person's desktops that have the IDE on. It cannot change
a file or Git history. A busy viewer can defer it. Include the requested path, lines or
revision in your reply so the person can find it even if the IDE stays closed.
The provider's `/ide` command is separate.
