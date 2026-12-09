---
name: kodosi-tidy-up
description: Use when the user asks to clean up, close finished sessions, or tidy their sessions.
---

# Tidy up sessions

Close finished sessions safely without destroying active work or uncommitted changes by surprise.

- Run `kodosi --json session list` (each entry includes status and `workingDir`). Only `done` or
  `failed` sessions are candidates to close; keep sessions that are working, waiting for the user,
  or showing a prompt.
- For candidates in a Git checkout, check `git -C <workingDir> status --short` to separate clean
  sessions from ones with uncommitted changes.
- Confirm with `kodosi dosi ask` before closing, naming the candidate sessions (stop your turn after
  asking). If some have uncommitted work, ask about those separately and call out the uncommitted
  changes clearly.
- Close only the confirmed sessions with `kodosi session close <session>`, remove them from
  `watching.md`, and report briefly what closed and what stayed.
