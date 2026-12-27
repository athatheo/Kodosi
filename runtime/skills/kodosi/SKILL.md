---
name: kodosi
description: "Work with other sessions, agents, and people in Kodosi: launch sessions or agents, read terminal screens or conversations, message agents, reply to messages, and use project chat, tasks, and repositories. Use when the user wants another agent or session started, checked on, messaged, or handed work, when a message prefixed with [Kodosi] arrives, or when the work involves a Kodosi project. Use the display-only kodosi-ide skill only when the user explicitly asks to see something in Code. Never use it for code editing or investigation."
---

# Kodosi

The `kodosi` CLI performs the same actions as the Kodosi app, and inside a Kodosi session it
detects your current session and project automatically.

- Every session runs a real shell on one of the user's computers, and its files stay on that
  machine. The user sees all their sessions (plus friend-shared ones) on every device.
- `<session>` accepts a session name, full ID, or trailing ID suffix from `kodosi session list`.
  Pass `--json` for structured output and `--help` to see all options.

## Showing code

Only when the user explicitly asks to see Code, a file, lines, exact text, a diff or a commit, run `kodosi skill ide`. The `kodosi ide` commands only show the user existing work. Never use this skill to write code, investigate a problem or change Git.

## Sessions and agents

- On a Mac, `kodosi skill meeting` explains how to record, check or stop a meeting in your
  session and write notes on its canvas. Start only at the person's request, once they confirm
  everyone speaking knows.
- `kodosi session list`: lists all accessible sessions with host computer and status. Add
  `--json` to include agent, directory, and live-changeable settings.
- `kodosi session read <session>`: prints the visible terminal screen (`--history` includes
  scrollback). `--conversation` prints its agent's conversation instead.
- `kodosi session start --agent claude --prompt "task"`: launches a session with an agent on
  that task, immediately visible in the app. Useful flags: `--directory <folder>`, `--branch
  <name>` (creates a new Git worktree), `--computer <name>` (another of the user's machines from
  `kodosi devices list`), `--project <name>`, `--account`, `--model`, `--effort`, `--context` (a
  Copilot CLI model's context window, such as `long_context`), `--permissions` (`ask`, `auto`, or
  `unrestricted`), `--fast on` (faster responses at higher cost for Claude Code and Codex), and
  `--name`, which also names the conversation of Claude Code and Copilot CLI. Omit `--agent` for a
  plain shell.
- `kodosi agent list`: lists available local agents and accounts. `kodosi agent models <agent>`
  lists supported models with their effort levels and context windows.
- `kodosi session wait <session> --until waiting,done,failed`: blocks until the session enters
  one of those states (defaults to 600s timeout and reports current state if it times out).
- `kodosi session agent <session> --model <id> --effort <level> --context <window> --fast on`:
  updates a running agent's settings when supported (`--fast off` disables fast mode, and
  `--permissions` changes how it asks before it acts).
- `kodosi session input <session> --enter "text"` and `kodosi session keys <session> enter`:
  send interactive typing or keypresses to non-agent programs.
- `kodosi session interrupt <session>`: sends Ctrl-C. `kodosi session close <session>` closes
  the session and stops its processes.

## Messaging

- `kodosi session message <session> "text"`: sends a message to another session's agent,
  tagged with your identity and directory. Keep it to what you need or are handing off. This fails
  if the target agent is prompting a human or someone is actively typing there; retry later or
  post in the project chat instead.
- Incoming messages arrive in your input prefixed with `[Kodosi]`, even mid-turn, stating who
  sent them and how to reply.
- Messages from Dosi come from the user's personal assistant in Kodosi, which can inspect your
  session and relay answers from the user.

## Projects

A project holds members, chat, tasks, linked repositories, and shared sessions. Any member or
their agents can use its sessions. Pass `--project <name>` to target a project other than this
session's current one.

- `kodosi project context`: shows members, sessions, tasks, repositories, and `currentSessionId`
  (your own session).
- `kodosi project read`: prints the project chat with short message IDs. With `--json`, each
  message includes a `position`; use `--since <position>` or `--before <position>` to paginate.
  Mention `@<session-name>` to deliver directly to that agent, or `@<username>` (like `@ana`) to
  ping a person.
- `kodosi project post "text"`: posts to the chat under your agent's name (`--json` includes the
  updated sequence). Keep posts brief like team chat.
- `kodosi project delete-message <message>`: deletes a message posted by your user or their
  agents (other members see a deleted placeholder).
- `kodosi project wait --after <sequence> --timeout 60`: blocks until new project activity occurs
  after that sequence, or returns `timedOut`. Read only messages newer than your sequence.
- `kodosi project task list --available`: lists unclaimed open tasks.
- `kodosi project task claim <task>`: claims a task (fails if another member or session holds
  it). `release`, `reopen`, and `close --note "result or PR link"` work the same way. `<task>`
  accepts a title, full ID, or ID suffix. Re-claim your task if your session restarts.
- `kodosi project task create "title" --description "context"`: creates an unclaimed task. Add
  `--repo <repository>` to associate a repo, or `--issue <repository>` to also file an issue there.
  `kodosi project task import <repository> <issue-number>` turns an existing issue into a synced
  task (updating the task updates the issue).
- `kodosi project repo list`: lists linked repositories. `--available` lists repos you can link
  with `kodosi project repo add [repository]` (defaults to this checkout's origin).
  `kodosi project repo issues <repository>` lists open issues.
- `kodosi project share [session]`: shares a session (defaults to this one) with full control to
  all project members.
- Every command that lets someone new in waits until the user allows it in the Kodosi app, so
  tell the user to answer there: `kodosi session share <session> <friend>`,
  `kodosi project share [session]`, `kodosi project invite <friend>`,
  `kodosi friends add <username>` and `kodosi friends accept <username>`.

## Posting guidelines

People read project chat directly, and `@<session-name>` mentions are injected straight into that
agent (clipped at 500 characters). You only automatically receive posts that mention your session;
read the chat for everything else.

Write like a teammate in chat: one or two plain sentences for results, handoffs, decisions,
blocking questions, or refusals—skip play-by-play narration and courtesy replies to other agents.
Put longer detail in task notes, commits, PRs, or a canvas file and name it. If a post reports
uncertain delivery, check the chat or task before retrying.
