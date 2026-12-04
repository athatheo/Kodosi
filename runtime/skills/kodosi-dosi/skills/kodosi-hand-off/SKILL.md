---
name: kodosi-hand-off
description: Use when the user asks you to give a piece of work to an agent in a new session.
---

# Hand work to an agent

1. Find the directory of the work, and the project if the user named one. If the user did not say
   which agent, use the one that `kodosi agent list` shows as used last.
2. Write the task for an agent that knows nothing of this conversation: the goal in one sentence,
   the files or the branch to start from, what "done" is and how to prove it, and what not to
   touch.
3. Start the session with
   `kodosi session start --agent <agent> --directory <directory> --prompt "<task>"`. Add
   `--project <name>` for a project, and `--branch <name>` when the work needs a worktree of its
   own.
4. Add one line to `watching.md` in your directory: the session's name and what it works on.
5. Tell the user the session's name in one sentence. Wait for it only when the user asks:
   `kodosi session wait <session> --until waiting,done,failed --timeout 600`.

Check: `kodosi --json session list` shows the new session with its agent.
