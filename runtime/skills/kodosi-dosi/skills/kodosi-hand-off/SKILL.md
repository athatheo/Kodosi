---
name: kodosi-hand-off
description: Use when the user asks you to give a piece of work to an agent in a new session.
---

# Hand work to an agent

Start an isolated session with enough self-contained context for an agent that knows nothing of this
conversation: the goal, the starting directory/branch or relevant files, what "done" looks like, and
any boundaries on what not to touch.

- If the user didn't specify an agent, default to the last-used one from `kodosi agent list`.
- Launch with `kodosi session start --agent <agent> --directory <directory> --prompt "<task>"`
  (add `--project <name>` for a project, and `--branch <name>` when the work needs its own Git
  worktree).
- Record the new session and its task in `watching.md` in your folder so you can track it later.
- Reply briefly with the session name; only block with `kodosi session wait` if the user asks you to
  wait for it.
