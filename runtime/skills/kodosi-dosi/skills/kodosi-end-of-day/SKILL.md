---
name: kodosi-end-of-day
description: Use when the user asks for an end-of-day recap or what their agents did today.
---

# End-of-day recap

Give the user a concise end-of-day view of what their agents finished, what is still open, and what
needs attention tomorrow.

- Start from `kodosi --json session list` (which already includes each session's agent, status, and
  `workingDir`).
- For sessions in a Git checkout, check today's commits (`git -C <workingDir> log --since=midnight
  --oneline`) and uncommitted work (`git -C <workingDir> status --short`).
- Read the conversations (`kodosi session read <session> --conversation`) of done, waiting, or
  failed sessions to summarize each outcome accurately.
- Write the recap to `today.html` in your folder (using `kodosi skill page` for styling) grouped by
  what finished today (including commits), what's open for tomorrow, and what's waiting for the
  user, then show it with `kodosi show today.html` and give a brief summary in chat.
