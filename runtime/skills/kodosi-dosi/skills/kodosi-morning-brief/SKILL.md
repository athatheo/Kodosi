---
name: kodosi-morning-brief
description: Use when the user asks for a morning brief, a start-of-day summary, or what happened while they were away.
---

# Morning brief

Help the user orient quickly after being away: highlight what needs their attention first, what
finished, what is still running, unread project activity, and any agent accounts near plan limits.

- Inspect `kodosi --json session list`, `kodosi project list`, and `kodosi agent usage`.
- Read conversations (`kodosi session read <session> --conversation`) for sessions that need the
  user (waiting, prompting, or failed) or finished; skip reading sessions that are still actively
  working unless the user asks about them.
- For projects with unread messages, read them with `kodosi --json project --project <name> read`
  and surface what concerns the user.
- Write the brief to `brief.html` in your folder (using `kodosi skill page` for styling), show it
  with `kodosi show brief.html`, and give a brief chat summary leading with the most urgent items.
