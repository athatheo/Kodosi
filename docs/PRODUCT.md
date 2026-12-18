# Kodosi

Kodosi is a native app where people and their coding agents work together in shared sessions and
project chats. The goal is to stay lean: expose useful capabilities and let people and agents
decide how to use them.

## Who it's for

Developers running coding agents in terminals, often across multiple machines, away from their
desk, or alongside friends. They want to see at a glance which agent needs attention, answer it
from any device, and let a friend or another agent jump into the same work.

## Core capabilities

### Every session in one place
Sessions from all your computers, plus sessions friends share with you, appear side by side on
every device. Each session is a real shell running on the computer that hosts it. A file that you
drop or paste into a session goes to that computer, and Kodosi types its path there.

### Attention and status
Each session surfaces what its running program reports: working, waiting for input, done, or
failed, and shows the helpers its agent started for as long as they work. Kodosi notifies you when
a session needs attention. You can mark a session or a project chat unread to come back to it, or
read without opening it; the mark shows on all your devices until you open it on one of them.

### Chat view
Any session running a supported agent can also be viewed as a chat: your messages, the agent's
replies and actions, the helpers working for it, and its prompts with clickable answer buttons.
When the provider sends readable thinking, it opens in a bounded scrollable panel while the agent
works and folds when the turn ends unless you toggled it. Each public reply stays in the
conversation where the agent wrote it, including updates between commands. Consecutive steps
and completed thinking share a quiet line that marks any reported question or failure even
when the call that started a helper succeeded. Opening that line shows
aggregated outcomes—including a filterable file list when many files changed—and a borderless step
rail with each step's reported arguments, results, errors and helper activity. A file shown on the
session's canvas has its own row with the Kodosi mark and an open arrow without absorbing earlier
steps; external references fold behind a quiet line when the provider reports them. Dosi's conversation uses the same quiet one-line trail above each answer: showing stacked marks for
touched sessions and projects, surfacing clickable session/project targets, memory updates, and
answered decisions when unfolded, and keeping open choice prompts interactive and Dosi canvas files
on their own rows above message actions.
You can find words in the loaded chat—unfolding matched thinking, steps or references—or quote
part of an answer in your next message without sending it yet.
Pictures and other files that you paste, drop or pick go with your message: pictures at the size
that the agents read and without where a photo was taken, other files as they are. The chat shows
your pictures and those pasted into the agent's terminal with the message. You can see what a tool
showed the agent without unfolding the steps: the first two distinct pictures sit under the summary
and a count opens the next one. Each step keeps its own pictures. When a tool reports reading or
writing an image file by name alone, the chat shows the name without opening the file. Pictures the
agent draws or a tool addresses to you stand on their own. Opening a picture shows it large in
place, from where you move through the chat's pictures.
Agents that support chat open in Chat by default. Choose Terminal in the launcher or Settings
to change how an agent starts. You can switch between the two views of the same conversation.
Antigravity CLI uses separate conversations, so choose its view before starting.
Typing `@` in a chat
names another of your running agents so the two can talk, and you can hand an agent's work to the
chat's agent, which reads the first agent's conversation and carries on without disturbing it.
Messages relayed from another agent, project chat, or person appear as incoming multiplayer cards
showing the sender's mark, owner, and clickable session or project chip instead of raw wrapper text.

### Sharing
Share any session with friends or with a project, from any of your devices. Everyone with access
gets full control.

### Projects
A project groups a chat, tasks, linked repositories, and sessions from multiple computers. You
can use a project solo and invite friends whenever you want. When you start a session, you can
choose a project. Starting from a project selects it for you. A session in a project goes to the
members who are friends of its owner, and a member who is not one sees whose sessions wait for a
friendship.

### Canvas
Every session has a canvas beside it where the agent can display files and use a shared browser.
Each person chooses whether to hear the active browser tab on their device. Everyone shares
playback controls. Switching tabs mutes the browser on each device.
Documents on the canvas are live, so people and agents can edit the same file simultaneously.
If the edit history cannot be recovered, Kodosi keeps it intact and opens the saved file read-only.

Only the owner's devices can view and control a computer's screen, even in a shared session.
Someone at the computer must enable screen sharing. On a headless Linux account the owner's
devices can start a virtual desktop. If input is unavailable, the viewer explains where the
person at the computer can allow control.

### Native apps

In a private session, the same agent that writes code chooses the computer, finds the window
and uses the app. No other agent or model is involved. **Watch** shows the window on another
device. **Follow agent** changes only your view. Click or type in the window to interrupt.
**Resume** lets the agent see what changed. **Stop control** leaves the app and terminal open.
If someone clicks or types in the window directly at the remote computer, control ends.
A viewer cannot resume it for them. Until control ends, other devices cannot watch that
computer's whole screen.

**Takeover** lets you direct the pointer yourself with short spoken or typed instructions.
On a supported Mac, choose **Menu** > **Takeover** to work in the front app without asking an
agent first. Ask where a control is, then tell Kodosi what to do with it. A new instruction
replaces a pending one. The microphone is optional. Only show Takeover when the device can
use Apple Intelligence or the session has eligible Copilot Decisions access.

### Notes
Everyone has a notebook of their own with two parts. **Notes** holds the notes that the person
writes, each with its time, in categories of their own, with pinning, search, and filters by date
and content; a note can be a prompts page, whose blocks copy with one click. **Calendar** has a
month to pick a day from and one page for each day with its tasks. A note takes Markdown as it is
typed: headings, nested bullets, numbered lists, checklists, quotes, code blocks that copy, tables
that are edited in place, images and files, and sketches. Notes import and export `.md` files. A
note or a selection goes to Dosi or to a running session from the Share menu or the context menu,
copies as Markdown, or goes to the system's share sheet. On a computer it has a window of its own,
which stays open beside the work until the person closes it, and on a phone or a tablet it is a page
of the app. The notebook lives on the device, and an account only syncs it: a computer has one
before anyone signs in, a device keeps its notebook open with no connection and after a sign-out,
and the notes that it wrote with no account join the account that signs in. It is never shared with
anyone.

A pen writes across typed lines and empty space on the same page. The page grows below the last
stroke. A finger scrolls or places the cursor, and Draw mode lets a mouse, trackpad or finger draw.
The collapsible pen toolbox holds Pen, Fineliner, Marker, Shapes (line, arrow, rectangle, circle,
triangle and diamond), Eraser, Lasso, paper, artwork from the canvas, and undo and redo.
Pens and markers have separate color and width presets. The eraser has three sizes and can return
to the last tool after one erase. Paper belongs to
the page: blank, ruled, thin, narrow, wide or dotted lines, dots, two sizes of squares, Cornell,
music staves, or a calendar for the page's month. A scribble over strokes erases them, a line held
still at its end straightens, the lasso moves, duplicates, recolors, or removes the strokes it
surrounds, and a tap of two fingers undoes, of three redoes. The page's ink or a lasso selection
can be saved as a PNG without the typed text or paper template.

**AI agents** opens a draft from the note or selection, or a separate request for a sketch.
Only ink the person chooses and previews goes into the draft as a PNG. They choose Dosi or
one of their own agent chats and review the message there. **New session** opens the launcher
without passing it the draft. The new chat becomes a choice, not an automatic recipient.
Picking a sketch or picture inserts a separate block. **Replace sketch** changes only the
selected sketch's paths, never the person's ink.

### Dosi
Dosi is your independent personal assistant in Kodosi. It runs on one of your computers with full
access to its shell, files, web, and tools, helps with anything you ask (Kodosi-related or not),
and inspects or acts on your sessions, agents, and projects via the `kodosi` CLI when needed,
asking you to pick from clear choices when a decision is needed.

Dosi has a canvas on each computer where it runs: the same canvas that a session has, with nothing
of its own kind. Dosi shows there what reads better than its words, and you open it from Dosi's
conversation on any of your devices. Dosi's canvas is yours alone.

You can send Dosi photos and files, with or without words. They travel to the computer you
chose before the message goes out. If that computer is unavailable, the attachments stay in the
draft instead of sending the words without them. The conversation shows which files you sent.

Dosi's workspace holds editable `SOUL.md` (persona and tone), `MEMORY.md` (durable memories up to
200 lines and 12 KB, with longer reference material in `notes/`), `AGENTS.md` (workspace layout),
and `skills/` (bundled Kodosi and workflow skills plus your own). `SOUL.md` and `MEMORY.md` sync
across your computers and are also editable in Settings, while Kodosi always supplies its built-in
operating rules directly to the agent. You have one conversation with Dosi. After a long silence its
agent starts fresh with that context and the last messages, so an old conversation is not summarized
again and again, and Dosi finds earlier words with a search.

On a phone or tablet you can also talk with Dosi: you speak, and it answers aloud, in English by default. Dosi
answers when you finished your thought, you can speak over it to stop it, and a short line tells you
that it works when an answer takes time. A talk needs no look at the screen: it goes on with the
screen off and behind other apps, so you can talk through a headset with the phone in a pocket. A
talk also starts from outside the app, by a phrase to Siri on iPhone and from the home screen or the
quick settings on Android, after the app's own lock, and the lock screen shows a talk while it goes
on, with a key that ends it. Short sounds tell you when Dosi listens, when it took your words, and
when the talk ends, and a few plain words end the talk, stop Dosi, or make it say its answer again.
While you talk, Dosi also tells you when one of your sessions starts to wait for you, is done, or
failed. By default your device turns speech into text and makes Dosi's voice.

**Use Soniox for speech** in Settings is optional. Each person supplies their own Soniox project
key. The choice and key sync encrypted to that person's approved devices. The device doing the
listening sends audio to Soniox; the device reading aloud sends the words to say. This also lets
people switch languages while talking to Dosi. Their agent still writes the answers. Takeover
uses on-device speech regardless of the setting.

### Meetings
On a Mac, any agent running in a session can transcribe a call or a meeting in the room. Dosi can
too. Start it yourself or ask the agent, once everyone speaking knows. The transcript grows on
that session's canvas, with the same audience as the session. A Dosi meeting stays on Dosi's
canvas. The Mac turns speech into text without keeping the audio. With Soniox enabled, start in
the Mac app and confirm everyone agrees to send audio to Soniox, or keep this meeting on the Mac.
When you stop, the selected
agent can write notes from the transcript.

### Mobile access
On iOS and Android you can start sessions on your computers, control your own or shared
sessions and join projects. Starting an agent in an existing idle session and browsing
provider conversation history require a desktop app.

In the shared browser and on [your computer's screen](GETTING_STARTED.md#a-computers-screen),
use one finger to tap, drag or scroll. Pinch to zoom and use two fingers to move the view.
Zoom affects only your device. Both views temporarily reduce picture quality while the device
runs hot.

With **Trackpad** on, slide to move the pointer, tap to click, hold and move to drag or tap
with two fingers to right-click. Two fingers scroll at the pointer even when zoomed in. On
the desktop, moving the pointer towards an edge brings more of the desktop into view.

### Sleep and wake
By default, a computer stays awake while an agent works or Kodosi installs or updates it.
An agent waiting for you lets the computer sleep. You can override this setting, put a
computer to sleep or wake it from any device. Kodosi shows whether it can wake each computer
and warns you before putting one to sleep if it cannot. The only setup hint is to turn on
Wake-on-LAN.

## Design decisions

### The terminal stays a terminal
Full control means typing, resizing, interrupting, and closing, running with the host user's
normal OS privileges. Kodosi doesn't insert permission tiers, sandboxes, or workflow machinery
between you and a terminal. Programs get standard Ghostty terminal behavior.

### Sharing means trust
A shared session runs under its owner's account, so anyone in it can do whatever the owner can do
there. Kodosi defends against the network, the backend, and unauthorized users, not against people
you explicitly chose to share with. Removing or blocking a friend revokes everything shared
between you.

Every change that lets someone new into your sessions or projects asks you first in the Kodosi
app of the device where it starts, including changes the `kodosi` command asks for on behalf of an
agent or of anyone typing in your sessions. The question is a warning that you accept twice: you
tick that you trust them, and the button that lets them in works only after a short countdown, so
nobody lets someone in by reflex. This guards against mistakes and agents, not against a person in
your shell, who acts as you. The computer that runs a session stays the only one that
writes who may enter it; your other devices ask it over the encrypted channel.

### Agents stay with their providers
Agents run through their own CLIs. Execution, prompts, permissions, settings, memory, and
conversation history remain with the provider. Kodosi launches an agent by typing its command into
a shell, passes a short note explaining that it's inside Kodosi, and makes the `kodosi` CLI and
skills available. The agent decides when to use them. Kodosi never reads provider credentials.

Copilot CLI is the one exception for settings. It only reads quiet output mode from its saved
config file, so Kodosi temporarily updates that setting while Copilot runs and restores it
afterward. Copilot also requires experimental features enabled to load Kodosi's chat extension
(which Copilot leaves enabled) and per-folder extension approval (which Kodosi grants for each
folder where it launches Copilot). Antigravity CLI loads plugins only from its own configuration
folder, so Kodosi links its plugin there while Kodosi runs and removes it when Kodosi stops.

Antigravity CLI's terminal app has no interface for add-ons, so its chat runs Antigravity CLI's own
server for editors in the session's terminal, which Google's terms allow for other apps. There it
works in a conversation of its own, so the person picks whether it opens in its terminal app or in
the chat.

### Chat and terminal are two views of a session
The agent still runs inside the session's terminal as usual; the chat is simply a structured view
of it. Supported agents report activity through their native extension or server interface, and
messages, answers, and stops travel back the same way. Kodosi never scrapes the terminal screen or
simulates keypresses for chat, so UI updates to an agent don't break it. Answering in chat answers
the agent's real prompt, and permissions stay with the provider. A message sent while the agent
works goes to the agent as early as its interface takes it, as typing in the agent's terminal
does: into the running turn where the interface takes it there, else into the agent's own queue
for its next turn, and otherwise it waits in Kodosi's queue. Stopping a turn never drops a message
that the agent hasn't read. Reconnecting to the same conversation keeps those messages in
the queue. If the conversation changes, unsent messages stay visible with an explanation so
the person can decide what to send again. The terminal stays visible until chat connects, so
startup questions stay in sight. Agents without chat stay in the terminal. Each device remembers
the view a person picks for a session.

### People and agents are equals in a project
Both humans and agents read and write the same project chat and tasks, and decide what to pick up
next; nobody assigns work. A chat message reaches a session only when the mention identifies
one session by name, ignoring case. An ambiguous name stays plain text in the project chat.
The session receives one line saying who wrote the message and where it came from. Delivery waits
if the agent is prompting a human or if someone is actively typing in that session.

### One host per computer
A single local host process owns all sessions on a computer. Desktop apps and the `kodosi` CLI
are equal clients of that host: actions from one immediately appear in the others, and an agent in
a shell can drive Kodosi just like a human in the UI. Interactive typing from a human always takes
priority.

### Data stays where it lives
A session's files stay on its host computer. Canvas files are ordinary files on disk, the
providers of linked repositories remain the source of truth for their issues, and Git credentials
never leave the user's machine.

### End-to-end encryption
Client devices encrypt session traffic, project data, and notes, and private keys never leave
devices.
The backend connects peers and relays ciphertext; two devices belonging to the same user connect
directly whenever they can reach each other. The server runs no commands. It can read a session's
name, agent type and reported state, but not terminal titles or contents. New devices can't access
anything until an existing approved device approves them, and a recovery key lets you keep your
friends and projects if you lose all your devices.

### Sessions outlive connections
Reconnecting restores current state without disrupting other viewers and without replaying input
whose delivery is uncertain. A stale connection can never control a replacement session, and
dropping offline doesn't alter sharing permissions. After you quit and reopen the app, your
sessions come back with their previous screen contents. An agent that a restart stopped in the
middle of a task goes on by itself only after a recent update, when the saved sessions match
that update and the agent is ready in time. Otherwise the session waits for someone to continue it.

### Calm error handling
Kodosi recovers automatically wherever possible. When something does need user action, it reports
the failure in plain language right where you can act on it, with a single recovery step, and
keeps technical details in the log.

## UX and language conventions

Keep sessions and project chats immediately accessible. Starting work, inviting someone, sharing
a session, and posting in a project should take minimal steps. Use plain language and native
platform interactions, show progress where the work happens, and add a control only when it helps
someone do the work.

User-facing text uses one consistent term per concept: **session**, **project**, **friend**,
**agent**, and **device**. A session's two views are its **terminal** and its **chat**, and an
agent's own history, kept by its provider, is a **conversation**. Terms like *host* and *runtime*
stay internal.

Kodosi is localized into English, German, Greek, Spanish, French, Italian, Japanese, Korean, and
Simplified Chinese. The `kodosi` CLI, logs, and internal error details stay in English.

## Apps

- The macOS, Linux, and Windows desktop apps run sessions on the computer's local host, join
  projects, and bundle the `kodosi` CLI.
- The [mobile apps](#mobile-access) connect to hosts and never run sessions locally.
- Desktop apps download updates in the background and restart to install them only while nobody
  uses Kodosi, no agent is busy, no session runs another program, and no desktop runs on a virtual
  screen, so an update never ends someone's work. One setting turns this off for people who want to
  choose the moment.
