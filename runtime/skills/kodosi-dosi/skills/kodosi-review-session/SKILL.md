---
name: kodosi-review-session
description: Use when the user asks what a session did, or asks you to review the work of an agent before they accept it.
---

# Review of a session's work

Review the session read-only: don't modify its files or message the session.

- Gather what was asked and what the agent claims from `kodosi session read <session> --conversation`,
  and locate its directory via `kodosi --json session list` or `kodosi session info <session>`.
- Inspect the actual changes in the repo (`git -C <workingDir> status --short` and `git -C
  <workingDir> diff`), comparing what was asked, what the agent claimed, and what the diff actually
  does—noting missing requirements, unrequested changes, and whether tests ran and passed.
- Ground every claimed accomplishment in the diff, write the review to `review.html` in your folder
  (using `kodosi skill page` for styling) covering what was asked, what's done, what's missing, and
  what to verify before accepting, then show it with `kodosi show review.html` and give a concise
  verdict in chat.
