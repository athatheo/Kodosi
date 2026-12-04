---
name: kodosi-end-of-day
description: Use when the user asks for an end-of-day recap or what their agents did today.
---

# End-of-day recap

1. Run `kodosi --json session list`. For each session with an agent, run
   `kodosi session info <session>` to get its directory.
2. For each of those directories that is a Git checkout, run
   `git -C <directory> log --since=midnight --oneline` and `git -C <directory> status --short`:
   the commits of today, and the work that is not committed.
3. For each session that is done, waits or failed, read the end of its work with
   `kodosi session read <session> --conversation` and write one line with its result.
4. Write the recap as a page `today.html` in your directory (`kodosi skill page` prints the
   template) with the groups "Finished today", "Open for tomorrow" and "Waits for you". Give each
   item its session's name, and its commits when it has some. Show the page with
   `kodosi show today.html`.
5. Answer in two or three sentences: what was finished, and what is the first thing for tomorrow.

Check: each commit of step 2 is on the page under its session.
