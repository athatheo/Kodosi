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
The loaded chat keeps recent activity in order. When it fills, earlier routine steps and
finished thinking give way before messages, replies, questions, failures and pictures.
Long sequences of tool calls leave room for earlier questions and replies. Older step details
can drop out of the loaded view. Each provider keeps its own conversation record.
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
In somebody else's session, words from the chat show who wrote them. All others count as the
owner's: the first prompt, and what anybody typed in the terminal.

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
Every session has a canvas beside it where the agent can display files (including `.svg` and
`.ink.svg` sketches) and use a shared browser.
Choosing Files with no files shows an empty page until someone adds a file or the person leaves it.
If the browser stops unexpectedly, the viewer waits for a retry before opening it again.
Each person chooses whether to hear the active browser tab on their device. Everyone shares
playback controls. Switching tabs mutes the browser on each device.
The browser saves downloads on the computer running the session. On a desktop, **Downloads**
lists the most recent files in that browser window. On the computer that saved them, choose
**Open** or **Show in Finder** (**Show in folder** on Linux and Windows).
A page's question shows while its tab is in front. Closing a tab asks the page first, so unsaved
words can stay.
Documents on the canvas are live, so people and agents can edit the same file simultaneously.
If the edit history cannot be recovered, Kodosi keeps it intact and opens the saved file read-only.
When another program changes the line of a text file that someone edits, the file keeps the
program's line, because one with both lines can break a program that reads it. The person who
wrote the other line sees it and can put it back. When a program changes the same place in a
sheet, slides or a PDF, whoever can edit chooses which version stays in the file. The other one
goes beside it as a copy, so neither is lost.

**Mark up** lets people show what they mean. It holds still the page, document, picture or shared
browser on the canvas, and nothing under the drawing reacts. The thing keeps its place, and a page
still scrolls. Everyone who has it on a canvas draws on one sheet with one red pen, so there is
nothing to choose first, and a name beside a new stroke says for a moment whose it is. One finger
draws and two move the page. Once a pen was used, only the pen draws, so the hand can rest beside it.

The marks are no part of the file. They stay in the memory of the session's computer until somebody
sends them or takes them off. They open by themselves for a person who looks at what somebody else
draws on, unless that person writes there. Whoever puts them away does so only on their own device,
and gets them back when somebody starts to draw there again. A dot on **Mark up** says that marks
wait. Pictures of the marked places go, with or without words, to who works there: the agent's chat,
its terminal, where the person still sends them, or Dosi. If they do not arrive, the marks and the
words stay.

Only the owner's devices can view and control a computer's screen, even in a shared session.
Someone at the computer must enable screen sharing. On a headless Linux account the owner's
devices can start a virtual desktop. If input is unavailable, the viewer explains where the
person at the computer can allow control.

### Code

On a computer, **Show Code in Canvas** in Settings adds **Code** to a terminal session’s canvas.
It starts turned off on each device. Turned off, it is fully off: the section is gone and
nothing of Code runs. A person can browse a folder, inspect changes and commits, type into
a file and stage or commit changes on the session computer. **Changes**
shows a changed file’s diff in the same place and leads back to the file. When the person asks
to see something, the agent can open Code or point to a file, lines, a phrase, a diff or
a commit. Agents know it as the IDE and hear of it only on a computer where it is turned on.
The display commands cannot edit files or change Git. An offered location waits
while the person writes, and one line above the code says so. Each viewer browses and selects
text independently.

Code saves to the session computer half a second after the last edit. Save requests an
immediate write. Closing Code also requests a save. If writing fails, only the open editor
holds the unsaved text. Closing it discards that text. Changes from an agent or another
session replace local edits. Undo cannot restore an older version over an external change.

Jumping to a definition or implementation uses an optional language tool on the session
computer. While it starts, or if it is missing, Code can suggest declarations with the same
name. Only a single confirmed result opens automatically. If the person scrolls or switches
focus, even a single result waits for a choice. An answer outside the checkout or without
a location clears the suggestions. Escape, a new jump, changing files or changing the text
cancels the lookup. Reading a file starts no language tools and installs nothing.
Someone can read without language tools altogether: with **Jump with language servers** turned
off, a jump lists declarations with the same name and starts nothing, and the list can ask the
tool for that one jump. A large project’s tool can take gigabytes of memory while it runs.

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
note or a selection copies as Markdown or goes to the system's share sheet. On a computer it has a
window of its own, which stays open beside the work until the person closes it, and on a phone or a
tablet it is a page of the app. The notebook lives on the device, and an account only syncs it: a
computer has one before anyone signs in, a device keeps its notebook open with no connection and
after a sign-out, and the notes that it wrote with no account join the account that signs in. It is
never shared with anyone.

The page has all the room of its window. Its keys float over it and step back while the person types
on a computer, the list slides in over the page where there is no room beside it, and one key puts
all of that away, so that only the page is left. What can be done with a note, and what there is to
know about it, is in its **More** menu.

A pen writes across typed lines, beside them and above them, as far as the paper shows, and the
paper has no end. The lines of words stay as they are when the pens come out. A finger scrolls or
places the cursor, and Draw mode lets a mouse, trackpad or finger draw, while two fingers move the
page. The pens float in a slim rail beside the page, on the side the person puts it, or in a row
under the title on a phone: three pens that each keep their own tip (Pen, Fineliner or Marker),
color and width, then Eraser, Lasso and Shapes (line, arrow, rectangle, circle, triangle and
diamond). One tap takes a tool, and a tap on the tool in hand opens its choices. The eraser has
three sizes and can return to the pen after one erase. A device keeps all of them as the person left
them. Paper belongs to the page: blank, dots, ruled, faint, narrow, wide or dotted lines, two sizes
of squares, Cornell, music staves, or a calendar for the page's month. A page for a pen has dots
until the person picks another paper. A scribble over strokes erases them, a line held still at its
end straightens, the lasso moves, duplicates, recolors, saves or removes the strokes it surrounds,
and a tap of two fingers undoes, of three redoes. The page's ink or a lasso selection can be saved
as a PNG without the typed text or paper template.

The bar with the K at the bottom of a note is the one place to ask an agent. The page goes with the
question as text and with pictures of its handwriting, drawings and photos, or only the part that
the person selected or holds in the lasso, so one tap on **Ask** is enough. **Sketch** asks for a
drawing. The question goes to Dosi or to one of the person's own sessions: the one asked last comes
first, and **New session…** starts one and picks it. The person keeps writing while the agent works.
The bar says when the agent needs the person, and **Open chat** leads there. The answer, with the
sketch if the agent drew one, lands below everything on the note that asked, also when the notes are
closed or the person writes there at that moment, and Undo takes it back. When Kodosi was closed
meanwhile, it lands once Kodosi opens again. If the note is gone or full by then, the answer stays
in the chat and the bar says so. The chat shows what the person asked, and below that the name of
the note as one line, which opens the words that went along. Dosi gets a long note as a file with
its name. A question can be stopped, and the agent stops with it unless somebody wrote in the chat
meanwhile. One that fails says why and can be sent again. When its agent is gone, the key says who
gets the question instead, and nobody gets it without that press. The folded bar names the agent
beside a small K and keeps the dot for open questions. Each device remembers whether the bar is folded
across all notes and calendar days. Hiding the tools temporarily leaves this choice alone.
A sketch or picture that the person adds from the canvas is a block of its own, and
**Replace sketch** changes only the sketch's paths, never the person's ink.

### Dosi
**Use Dosi** in Settings turns it on or off for this device. Until you choose, Dosi appears only
when you already have a conversation with it. To use it from a phone, enable it on a computer
as well. Turning it off keeps the conversation.

Each computer keeps its own Dosi agent, account, model and effort. You can change them from
your phone for the computer you picked. Changes apply to the next message and leave the
choices for new sessions alone. Spoken replies still use low effort or less to keep the
conversation moving.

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
and `skills/` (bundled Kodosi and workflow skills plus your own). `SOUL.md` and `MEMORY.md` belong
to your account: they sync across your computers and are also editable in Settings. Kodosi always
supplies its built-in operating rules directly to the agent. You have one conversation with Dosi.
After a long silence its agent starts fresh with that context and the last messages, so an old
conversation is not summarized again and again, and Dosi finds earlier words with a search.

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

### Reporting stays in the context menu

A person can report a reply, a picture, a sketch, a project message or another person.
The form shows the sending account and the receiving server. It starts empty. A person
can add an excerpt, edit it and decide what to send. Opening the form, reading a message or
using the terminal never submits anything. Blocking someone is a separate choice.

### Agents stay with their providers
Agents run through their own CLIs. Execution, prompts, permissions, settings, memory, and
conversation history remain with the provider. Kodosi launches an agent by typing its command into
a shell, passes a short note explaining that it's inside Kodosi, and makes the `kodosi` CLI and
skills available. The agent decides when to use them. Kodosi never reads provider credentials.

Kodosi's chat reaches Copilot CLI as an extension, which Copilot still calls experimental. Kodosi
turns on that one feature with a variable in its own terminals, so the person's settings stay as they
are, and approves its extension in each folder where it launches Copilot. Antigravity CLI loads
plugins only from its own configuration folder, so Kodosi links its plugin there while Kodosi runs
and removes it when Kodosi stops.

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
for its next turn, and otherwise it waits in Kodosi's queue. A question from a note waits until
the agent rests and gets a turn of its own, so its answer is about nothing else. Stopping a turn
never drops a message that the agent hasn't read. Reconnecting to the same conversation keeps
those messages in the queue. If the conversation changes, unsent messages stay visible with an
explanation so the person can decide what to send again. The terminal stays visible until chat
connects, so startup questions stay in sight. Agents without chat stay in the terminal. Each
device remembers the view a person picks for a session.

The mic in a session chat dictates a draft. Stopping, leaving the chat or pausing never sends a
message. A file selected for one conversation cannot follow a switch to another conversation.

Unsent text stays on the device where you wrote it. It comes back when you open the same
conversation, terminal, project, Dosi, new session or marks again, also after the app was closed. It
never goes to another device or the agent until you send it. If the connection falls while a message
is on its way, Kodosi sends it again by itself, and it arrives once. Reopening a draft does not
reopen files. A text of more than 100,000 letters is too long to keep, and Kodosi says so once.

A message that is begun keeps its box when the agent asks something, so no word of it ever answers a
question: it is begun once it has words, a quote or files, while you dictate it and, on a phone or
tablet, while the keyboard is on the screen for it. Send puts it behind the question. Choose an answer
above the box, or press **Answer** to give it in words. The message then steps aside and comes back
whole when the question is closed.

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
If the original folder is missing, Kodosi leaves the command at the prompt so the agent cannot
start in another folder by itself. On the computer that runs the session, a note names the missing
folder and explains both choices.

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
