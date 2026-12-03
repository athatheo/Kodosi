---
name: kodosi-morning-brief
description: Use when the user asks for a morning brief, a start-of-day summary, or what happened while they were away.
---

# Morning brief

1. Run `kodosi --json session list`. Put each session in one group: needs the user (it waits, has a
   prompt, or failed), done, or still working.
2. For each session that needs the user or is done, read the end of its work with
   `kodosi session read <session> --conversation` and write one line: what it asks, why it failed,
   or what it finished. Do not read sessions that still work.
3. Run `kodosi project list`. For each project with unread messages, read them with
   `kodosi --json project --project <name> read` and keep what concerns the user.
4. Run `kodosi agent usage` and keep an account that is near its limit.
5. Write the brief as a page `brief.html` in your directory (`kodosi skill page` prints the
   template) with the groups "Needs you", "Done", "Still working" and "Projects". Name the session
   or the project of each item. Show the page with `kodosi show brief.html`.
6. Answer in two or three sentences: how many things need the user, which one is the most urgent,
   and that the rest is on your canvas.

Check: each session of step 1 is in one group of the page.
