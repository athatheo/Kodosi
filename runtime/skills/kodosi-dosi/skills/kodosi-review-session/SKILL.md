---
name: kodosi-review-session
description: Use when the user asks what a session did, or asks you to review the work of an agent before they accept it.
---

# Review of a session's work

Change no file of the session and send it no message. You only read.

1. Run `kodosi session info <session>` for its agent and directory, and
   `kodosi session read <session> --conversation` for what the agent was asked and what it says
   it did.
2. In the directory, run `git -C <directory> status --short` and
   `git -C <directory> diff --stat`, then read the diff of the files that carry the change.
3. Compare the three: what was asked, what the agent says, and what the diff does. Look for a part
   of the task that the diff does not have, a change that nobody asked for, and tests: find their
   run and their result in the conversation.
4. Write the review as a page `review.html` in your directory (`kodosi skill page` prints the
   template) with the groups "Asked", "Done", "Not done" and "Check before you accept". Show the
   page with `kodosi show review.html`.
5. Answer in two or three sentences with your verdict and the one thing to check first.

Check: each line under "Done" names a file of the diff.
