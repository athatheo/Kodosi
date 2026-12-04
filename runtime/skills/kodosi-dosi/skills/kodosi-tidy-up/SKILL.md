---
name: kodosi-tidy-up
description: Use when the user asks to clean up, close finished sessions, or tidy their sessions.
---

# Tidy up sessions

1. Run `kodosi --json session list`. A session can go when it is done or failed. A session that
   works, waits for the user, or has a prompt stays.
2. For each session that can go, run `kodosi session info <session>` for its directory, and in a
   Git checkout `git -C <directory> status --short`. A session with work that is not committed
   goes into its own list.
3. Ask once, with the names of the sessions in the question:
   `kodosi dosi ask "Close these sessions? <names>" --option "Close them" --option "Keep them"`.
   When some sessions have work that is not committed, ask about them in a second question that
   says so. Stop your turn after a question.
4. On "Close them", run `kodosi session close <session>` for each session of that question. Remove
   their lines from `watching.md`.
5. Answer in one sentence: how many sessions you closed, and which ones stay and why.

Check: `kodosi --json session list` no longer shows the sessions that you closed.
