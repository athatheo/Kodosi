# Architecture

```mermaid
flowchart LR
    App["Desktop app"] -->|local connection| Host["Kodosi host: Rust runtime"]
    CLI["kodosi command"] -->|local connection| Host
    Host -->|PTY| Shell["Shell / agent CLI"]
    Host <-->|HTTPS + encrypted WebSockets| Backend["Kodosi backend"]
    Phone["iPhone, iPad and Android apps: viewer runtime"] <-->|HTTPS + encrypted WebSockets| Backend
    Other["Another participant's host"] <-->|HTTPS + encrypted WebSockets| Backend
    Backend --> DB[(PostgreSQL)]
    Host --> OIDC["OIDC sign-in"]
```

## Runtime and host model

Each computer runs one Kodosi host process built from the Rust runtime. The host manages PTY
shells and owns that machine's sessions, device identity, encryption, and project state. Both the
desktop app and the `kodosi` CLI connect to it locally, and whichever client runs first spawns the
host if it isn't running yet.

Every connected client receives live session and project state, so actions taken in one client
appear immediately in the others. If a client falls behind the event stream, it drops queued
events and fetches a fresh full snapshot instead of stalling the UI. The host tracks terminal
emulation state using Ghostty's VT library, and the apps render it with Ghostty.

The desktop apps also call the runtime in their own process for the rules of the main stage: which
sessions show, in which layout, which one the person works in, and which session takes the place
of one that started again. The runtime decides each step from the stage that the app gives it, and
the app keeps that stage, draws it, and saves it, so the Mac app and the Linux and Windows app
follow one set of rules.

Mobile apps (iOS and Android) embed the viewer build of the Rust runtime, which doesn't host
sessions. They notify the runtime on foreground, background, and network transitions. Shortly
after going to the background, the runtime closes all sockets and timers so the app uses no
background connections and relies on push notifications instead; returning to the foreground
re-establishes connections.

While an agent works in one of its sessions, the host asks the operating system to hold off the
sleep that starts by itself when nobody uses the computer, and it keeps the request for a short
time after the last agent stops. An agent that waits for its person doesn't count. Each computer
has a setting that keeps the request always while the computer is plugged in, or never. The request
never stops a sleep that a person starts.

The host persists session snapshots as they change. After Quit, the next host instance restores
them on request with their previous screen contents and the command needed to resume each agent's
conversation. Restored sessions get a new ID that references the replaced session ID so remote
views follow automatically.

The order that a person gives the sessions of a folder by dragging them in a desktop app's sidebar
stays with that device's runtime, so every app on the device lists them the same way. A restored
session takes the place of the one it replaces. Pins and their order belong to each app's stage.

Each snapshot also notes whether the session's agent was in the middle of a task. A host that
stops to install an update leaves a note of that, and when the next host starts soon after, those
agents continue on their own once they report that they are ready. After any other stop, the
session offers to continue its agent until someone does, types, or the agent works again. The host
tells the desktop apps whether a restart now would lose nothing while nobody uses its sessions,
and apps that update automatically install a waiting update then.

## Sessions

### Streaming and connections

The computer that starts a session owns its process, state, and output ordering. Each attached
view receives an initial checkpoint followed by ordered updates with bounded buffering. On macOS
and Linux, a PTY hands a large write of a program over in pieces. When a piece shows that more
follows, the host waits a moment for the rest and passes on what arrived as one update, so a view
seldom draws half of a screen that a program redraws without synchronized output. Remote views
receive updates over per-view end-to-end encrypted channels relayed through the backend.

Encrypted frames move onto a QUIC connection between the viewer's and the host's devices: a
direct one when they belong to the same user and can reach each other (on the same LAN or through
NAT traversal), and otherwise one through the backend's UDP relay, which forwards its packets
unchanged. The devices of two people meet only through the UDP relay and trade no addresses, so
neither learns the other's. Frames fall back to the relay pipe if the connection drops, without
requiring a new checkpoint and without dropping or duplicating frames. The relay pipe stays open so the backend can
still tear down the channel immediately if access is revoked.

On a QUIC connection, the video of the canvas browser and screens leaves the ordered channel, so
that a lost packet delays only its own frame. Frames travel as QUIC datagrams, split into shards
that each fit one packet. A frame has as long to arrive as its size needs at the rate that the link
carries, so a whole new screen also gets through a slow link. Frames carry Reed–Solomon parity only
after the path lost packets lately, and the host sends a missing shard again only while its frame
can still arrive in time. The viewer hands frames on in order, and a keyframe or anchor passes the
frames still missing before it. The host tells the stream of each frame that cannot arrive, and the
stream repairs the picture at once, so no viewer waits for a frame that nobody sends again.
SCReAMv2, a congestion controller made for interactive media, runs the QUIC connection: it keeps
the queue that it builds short and tells each stream the bitrate that its share of the path
carries. Loss without a queue, from a radio or a policer, lowers the bitrate only beyond what
parity and resends repair. The bitrate rises only as far as the video that was sent shows that the
path carries, so a still screen does not raise it. The streams' JSON messages, and everything on
the relay, stay in the channel.

If typing or another request goes unacknowledged for too long on a remote view, the viewer flags
the session as stalled and displays a reconnecting state while letting the user keep typing. The
host never replays input whose delivery is uncertain, and a stale view can never control a
replacement session. Queued work held back during a brief drop flushes once on the next channel.
Terminal traffic has priority over canvas traffic: terminal output is scheduled ahead of live
document and browser frames, and while someone is actively typing, canvas frames are throttled to
a small slice of the link.

Apps tell their host which sessions are currently visible on screen, and whether their window is on
the screen. Remote channels stay open only while a client is viewing the session or sending work to
it; hidden sessions keep their last frame while receiving status and alerts through the backend.

### Sizing, input, and appearance

A terminal adopts the dimensions of whichever view last had user interaction (focus or input).
Passive resizes, or focus changes triggered merely by window activation or reconnection, don't
resize the terminal. Interactive input from UI views always takes precedence over input from the
`kodosi` CLI.

Every terminal uses its host computer's light or dark appearance across all viewing devices. The
local desktop app reports its appearance to the host (headless hosts retain their last known
appearance). The host answers terminal color and theme queries accordingly and notifies programs
subscribed to color-scheme change events.

### Status and notifications

The runtime determines each session's status (working, waiting, done, failed) from the running
program's own reports, and clients render that state. The host forwards only the agent type and
status to the backend, never terminal text, and the backend distributes it to everyone with access.

When a session enters a waiting, finished, or failed state, Kodosi notifies the owner once on the
device they're actively using:

1. Each app reports user presence (active in Kodosi, active in another app on that computer, or
   idle) to its runtime, which relays it to the backend.
2. The host sets an unseen flag on the session state and sends it with the status update.
3. If the owner is actively in Kodosi, only the in-app status indicator updates. If they're in
   another desktop app, that computer's runtime displays a desktop notification. If all devices
   are idle, the backend sends a mobile push notification after a short grace delay (playing a
   sound only for waiting sessions). During that delay, any computer whose display is still awake
   shows its local notification first so someone who simply paused typing can answer right there.
4. If an unseen waiting session still hasn't been viewed when the user steps away from all
   computers, it delivers to their phones then (and to any other computer that hasn't shown it
   yet). Each device displays a given unseen event at most once.
5. Opening the session on any device clears the flag on the host, dismisses the notification
   everywhere, and prevents re-notifying for that state.

A person can also mark a session or a project chat unread, or read. The backend keeps these marks
per person, as it keeps the cleared watermark of a chat, and tells the person's devices when one
changes; they never notify. Each device shows a marked session as unseen and a marked project as
unread, and takes the mark back when the person looks at the session or starts reading the chat
there. A look that was already going on when the mark came does not count, so what the person marks
while it is on screen stays unread until they look at it again. Marking a session read also clears
the host's unseen flag, as opening it does.

### Remote host calls

A device can open an end-to-end encrypted channel to the host of another computer belonging to the
same user. It works like a view's channel but reaches the host itself, which serves launcher
queries on it (listing available agents and folders, and starting new sessions) and power calls
(putting that computer to sleep, its stay-awake setting, and the wake calls below). The host
treats it like another client and accepts calls only from the user's own approved devices. While an
app of a device is on the screen, the device also keeps one request open to the host for the folder
of each of its sessions and what each shows under its name, so that it lists the user's sessions
there in their folders and with their agents' summaries before opening them. The request names the
version that the device has, and the host answers when its sessions show something else, so a
summary arrives as the agent changes it, and nothing travels while no app is on the screen. A
session list that the CLI or Dosi reads asks each host once.

### Waking a computer

A sleeping computer answers nothing, so everything that a wake needs must be known before it
sleeps. While a computer is awake, it reads how it can wake: the hardware address and network of
each card, whether the card uses a cable, the address of its router, and the wake setting of the
operating system. The user's other devices ask for this over a remote host call and keep the
answer, which also says when the computer stays awake. The backend never gets it.

The wake signal is a broadcast on the local network of the sleeping computer, so a device of the
user on that network must send it. The device that asks sends it itself when it is on that network
and its system lets an app broadcast. Otherwise it asks each awake computer of the user to send it,
through a remote host call, and a computer on another network declines. Two networks count as the
same when they have the same address range and the same router; when a router is unknown, the
public address decides. The device repeats the signal until the computer is online again, and
gives up after a time with one thing for the person to do.

What a computer reads is only an expectation. A wake test puts the computer to sleep, wakes it and
tells it the result, which the computer keeps with the card that it tested. A test counts only when
a wake signal went out and the computer itself saw a real sleep. Windows with Modern Standby stays on
while it sleeps, so its apps cannot see the sleep, and it offers no test.

From what it keeps and who is online, each device's runtime decides what its apps show of a
computer: asleep while a wake can reach it or is on its way, and offline otherwise, the key that
wakes it or tests its wake, and the sign of a wake. Every app and the `kodosi` command show the
same.

## Backend and projects

A single ASP.NET Core service handles the HTTP API and WebSocket relays, storing metadata and
ciphertext in PostgreSQL. Terminal streams are relayed in memory and never stored. On one UDP port
the service answers STUN, so devices learn their public addresses, and relays QUIC packets between
the two devices of an allocation that it gives to both ends of a pipe; it forwards the packets
unchanged, as QUIC encrypts them end to end.

Client devices encrypt and sign project messages, tasks, and repository links. The backend stores
the ciphertext, assigns sequence numbers, and notifies project members when something changes so
each device fetches new items. Deleting a message publishes a new empty version from the original
author in the same slot. Clearing a chat saves a per-user watermark on the backend so all of that
user's devices hide the same messages. Repository issue actions run locally on the user's machine
using their own Git or CLI credentials. See [Security](SECURITY.md) and the
[encryption design](CRYPTOGRAPHY.md).

## Agents

Kodosi integrates with agents solely through their public CLI interfaces. Each terminal sets
environment variables pointing to Kodosi's context note and skills stored inside Kodosi's own data
directory. Kodosi leaves nothing behind in an agent's own folders: whatever it changes there while
it runs, such as the Copilot CLI settings that [PRODUCT.md](../PRODUCT.md) describes or the link to
its plugin that Antigravity CLI loads only from its own folder, it restores when it stops, and a
host that starts after a crash takes over whatever the previous one left. Antigravity CLI's
terminal app reports its state only to a title command, so Kodosi passes one for the session that
runs the person's own title command when they have one and tells the host which conversation the
app shows, which a restart resumes.

When a project chat message mentions a session by name, the host types it into the agent running
there; `kodosi` CLI commands can similarly message agents on any computer. Live changes to a running
agent's model, effort, context window, fast mode, or permissions are typed using the agent's own
slash commands, except the effort and context window of Copilot CLI, which its terminal has no
command for and its chat link changes. Kodosi knows a running agent's settings from the command that
started it and the changes it typed, and an agent that reports to its chat also tells the model and
context window that it runs, which take precedence. So an agent on its own default model, or one
switched in its terminal, still offers the windows of its model. The host only injects input when
the agent can safely accept it, never while the agent is waiting on a human prompt or while a person
is typing. A name that a person gives a session also names its Claude Code or Copilot CLI
conversation, at the agent's start and through the agent's rename command. A name that Kodosi made
up does not, so it doesn't hide the titles that these agents give their conversations.

The launcher learns each agent's models and efforts from the agent's own CLI, except Claude Code's
model aliases, which Kodosi lists itself. For Copilot CLI it asks
Copilot's own server, the one that also reports the account's plan usage, which lists the models of
the signed-in account with the efforts and context windows that each one takes. That server signs
in by itself and starts no conversation for the question; when it can't answer, Kodosi falls back
to Copilot's help text.

## Chat

Chat is an alternate view of a session alongside its raw screen. Agents feed structured events to
the host through their native extension or server protocol:

- Claude Code uses a module inside Kodosi's plugin that talks to a host socket passed via the
  terminal environment.
- Codex connects to an app server started by the host via the environment address, and the host
  attaches to that server as a second client.
- Copilot CLI loads a Node extension from Kodosi's plugin (passed on Copilot's launch command)
  that connects to the host socket, or to a named pipe on Windows because Node doesn't support
  Unix domain sockets there.
- Antigravity CLI's terminal app has no extension interface, so `kodosi acp -- agy acp` launches
  the user's own Antigravity ACP server in the session's folder and environment, speaks the Agent
  Client Protocol to it like an editor, and relays events to the host socket. Its chat is a
  conversation of its own, in which the server asks the agent's questions in forms. Plan limits
  come from the agent's own `agy -p /usage`, which answers without a model call.

The host turns these reports into structured chat state: user messages, agent replies, tool calls,
pending questions, the agent's task list, and conversation metadata. Replies, answers, and stops
flow back over the same channel.

The host keeps no copy of a conversation. When a chat links to its agent, as after the agent or the
host starts again, the agent's extension or server reads the earlier messages back out of the
agent's own record, so a view that opens again and every other device get the same chat.

A message waits in the host's queue only until the agent's interface takes it. Codex, Copilot CLI
and Antigravity CLI's server take it into the running turn and read it before their next step.
Claude Code takes a plugin's prompt into its own queue while it works, which its terminal shows, and
gives the queued prompts to the model when the turn ends, while a prompt typed in its terminal joins
the turn at the next step.

The pictures and other files of a message come with it from the app, and a picture or a file pasted
into a terminal reaches the session's computer the same way. Only the apps have the codecs of the
pictures that people take, such as HEIC, so each app makes a picture ready for an agent by one rule
of the runtime, which it reads through the runtime's library: a picture in a format and a size that
every agent reads, and that its EXIF does not turn, goes as it is, and any other is encoded again,
upright, as small as the agents' vision reads it and within the bytes that the runtime keeps for
one. The app reads and encodes pictures off its main thread and hands the runtime their files. The
runtime takes the metadata out of every picture, such as where a photo was taken, before it leaves
the computer for an agent or a terminal of another, also out of a picture that goes as a file, and
keeps only the EXIF orientation of a picture that reaches it on its side without an app. Any other
file goes as it is, under its own name, as does a file for the canvas. The chat answers each
message: the app clears a message from its composer only once the chat took it, and otherwise says
why. The runtime waits for the answer as long as the files take to upload. The app keeps one id with
a draft while it sends the draft again unchanged, and the chat remembers the ids of the messages
that it took, so that a message that may have arrived and is sent again reaches the agent once.
Codex and Copilot CLI get the pictures as their own picture input. Claude Code takes only text from
a plugin, so the message names each picture in a line from Kodosi, and Claude Code reads the picture
with its Read tool. Every agent gets each other file as a line from Kodosi that names its path, and
reads it with its own tools.

A file dropped or pasted onto a terminal of the same computer goes in as its path, escaped for the
shell. For a session of another computer, the runtime sends the file over the session's encrypted
channel instead, one file at a time at the measured speed of the link, and the host pastes the path
of its copy; `kodosi session file <session> <file>...` does the same for agents and scripts. A file
that a person adds to the canvas of a session of another computer goes the same way, while the
pictures and files of a chat message travel inside the message on the chat's pipe.

The session's computer keeps the pictures and files of pastes and messages in a private folder of
the session in the host's data folder, where each keeps its name and a file of the same name with
other bytes gets a number. Agents keep only the path of a file in their conversation and read it
again when they need it, also after they compacted the conversation or resumed it, so the session
keeps the folder until it closes, also across restarts of the host or of the computer after which it
comes back under another id. The runtime types each path as the session's shell reads it: in the
quotes of PowerShell or cmd, so that neither runs or expands part of a name, and else as Ghostty
types the path of a file dropped on it, so that agents take a picture's path as the picture.

The chat shows the pictures themselves: those that people send or paste into an agent's terminal,
those that a tool gives an agent, such as a screenshot that it looked at, and those that an agent
draws or that an MCP tool addresses to the user alone. An agent's link reports each picture's bytes
once, or the host reads the file that the agent names, without changing it. The host takes out the
picture's metadata and keeps it under a name from its content in a folder of the chat's pictures,
while a picture that a person pasted or sent shows from the session's files. The chat carries only
that name and the picture's upright size, so that a view keeps its room before the picture comes. A
picture that a tool gave the agent shows once a person opens that tool call; one that the agent drew
or that is addressed to the user shows on its own. A session keeps the pictures of its chat within a
room of their own and lets go of those used least lately, and the host empties their folder when it
starts. The agents keep the conversations, so a chat that links again reads the pictures back out of
the agent's record where the agent keeps them. The chat never loads a picture from a web address
that an agent's words name, since a request to that address could carry what the agent read to
someone else.

A view shows a small copy of each picture until a person opens it. The session's computer makes a
small copy only when a viewer first asks for one, one at a time, and keeps it beside the picture,
so that a picture that nobody looks at costs nothing, and a small picture is its own copy. Each
device's runtime fetches a picture through the chat's encrypted pipe when its app shows it, part
by part, and keeps it in a cache of its own that stays within its room and empties when the runtime
starts. It keeps a whole picture only when its bytes match its name, and the app gets the file to
decode at the size that it shows.

Each chat also lists the agents of the other sessions that its agent can reach, as its host's
session list has them. A message that names one with `@` reaches the agent as the person wrote it,
followed by one short Kodosi line for each named agent: its agent kind and the command that shows
its details. A hand-off asks the agent to continue another agent's work and to read that agent's
conversation with `kodosi session read <session> --conversation`, which takes it from the other
session's chat without a message to its agent, with the paths of its pictures and files when that
session runs on the same computer. The host reads its own lines back out of the agent's record, so
the chat shows the person's words, the named agents, the pictures and the files apart, also after a
restart.

The host also reports which view an agent primarily runs in: the terminal, or the chat for an agent
whose chat is a session of its own, which switches back to the terminal while it waits for sign-in.
An agent that the launcher started with its chat chosen reports the chat as soon as its chat
connects, and the host keeps that choice with the session's restart record. Clients open on that
default view, and a user's manual toggle sticks unless the agent explicitly signals a view change
(for example, switching back to the terminal for sign-in). Each device's runtime keeps its own
toggles and tells its client which view to show, so the rule is the same in every client.

An agent writes its answers, and its helpers their words, in Markdown. Each device's runtime reads
the words into the blocks that a client draws (paragraphs, headings, the items of lists, quotes,
code and tables) and finds the web addresses and the paths of files in them. A client only draws
the blocks with its own text and layout, so an answer has the same structure in every client, and a
link in it opens the same item of the session's canvas, which the runtime also decides. The words
come from anyone, so the runtime gives a client no more blocks, styles and characters than it can
draw at once, and the words after them as plain words.

People write to people, so the runtime reads a person's words, in a project's chat as in a session's
chat and in Dosi, one line at a time, as Markdown within that line: strong, emphasis, code, struck
words, links to web and mail addresses, and bare web addresses, also those that start with `www.`.
Nothing in one line joins the next, and every space, line break and character reference stays as
written, as does a backslash at the end of a line. The signs of a heading, a list, a quote, a table,
a block of code or HTML stay words, and the words lead to no file. The runtime also finds the people
and sessions that the words mention with `@`, by the rule with which the host delivers a project's
message to the sessions that it mentions: an `@` that starts a word, and the longest name after it
that ends a word. Of two names that are as long, a client shows the mention on the one that it lists
first, and every client lists people before sessions; the host delivers to the later of two
sessions, as it always has. The place that the words come from bounds their length, so they read
whole, with every link and mention, in time that grows only with their length, however hostile the
words or the names. A client draws these runs as it draws an agent's blocks, and keeps the runs that
it read within one bound on their size, the same in every client, which counts each run, so hostile
words that read as many runs cannot grow its memory past that bound.

Chat never reads the terminal screen or synthesizes keystrokes, so terminal UI changes in an agent
don't break it. Every event field is optional, and agents without chat hooks still work normally in
the terminal view. Chat state is treated as terminal content and rides a sub-stream of the
terminal's encrypted channel, syncing an initial snapshot followed by incremental updates.

## Canvas

The host manages each session's canvas: files shown by the agent, its shared browser, and, on a
computer that shares it, its screen. The canvas manifest syncs with session state to local clients and over the encrypted terminal channel
to remote devices. It also names the host's home folder, so that a path from the home in the
session's chat opens its file on the canvas from every device. Reading and adding files travel over
the same encrypted channel.

A session on a Git branch of its own counts the lines its branch changed since the branch started,
including new files that Git does not track yet, and shows the diff on its canvas when someone asks
from any device.

### Live documents

[documents/](../documents/) is an independent library with zero Kodosi imports. On the host, a
single async task owns each open document and serializes edits in order, broadcasting accepted
operations to every viewer. There is no CRDT: position-dependent edits only apply against the
latest revision, and otherwise the client rebases and retries. Failed saves return an error only
to the sender.

The host applies each client edit batch at most once and persists that record across close/reopen
cycles. If a batch is rejected or its delivery is uncertain, the viewer drops it and notifies the
user rather than risking double-application. The host maintains a journal, saves files in place,
and merges external modifications made by other programs.

Document UIs load as a single static page inside a locked-down webview with no network access.
The page runs only its own scripts, and the PDF view also compiles pdf.js's WebAssembly, which
decodes scanned images and converts ICC colours; nothing in a view evaluates text as code.
Messages route through the app to the host (over the encrypted terminal channel for remote devices).
Agents edit live documents through the same server via `kodosi doc`. The Tauri app in
`documents/app/` is an independent desktop wrapper around the same crates.

### Shared browser

[browser/](../browser/) is also a standalone library. The host spawns one offscreen Kodosi Browser
window (Chromium via prebuilt CEF) per session, with no visible native window on the host
machine. The host downloads and updates the browser binary from a signed update feed. Host and
browser communicate over a versioned local protocol, and a host only connects to an engine
matching its exact protocol version. The host starts each engine with the person's privacy choices
as Chromium features, which Chromium reads only at start, so a change of choice starts the running
engines again and their windows open again at their last page.

Devices only subscribe to browser frames while the canvas browser is actually on screen. On macOS
viewing a local session, the browser renders directly into a Core Animation layer composited into
the app window by the window server. For remote devices and other platforms, the engine encodes a
single shared video stream whenever at least one viewer is watching. The host selects direct
compositing or video per viewer.

The viewport tracks the dimensions of the active viewing device (the one that last interacted, or
another of the same user's devices once they open the browser there). Encoding targets the
highest-DPI viewer's pixel density within encoder limits, and static pages progressively refine
until sharp. During resizes, clients hold their previous frame until Chromium finishes painting at
the new size, hiding Chromium's placeholder flashes.

Encoded frames and pointer/keyboard input travel over the terminal's encrypted channel, the frames
as datagrams of the direct connection when there is one. The agent
controls its window via `agent-browser` over a host-managed local port scoped strictly to that
session's tabs. Private sessions share one persistent browser profile; shared sessions each get
an isolated, ephemeral profile tied to the session's lifetime.

### Screens

[screen/](../screen/) is a standalone library with no Kodosi imports. Kodosi Screen, a helper
program, captures the screen and plays viewers' input, and the host links to it with the same
messages on every system. People see it only under the name Kodosi, also in the permission
questions and lists of macOS. On a Mac it is an app inside Kodosi's bundle that the host opens
through Launch Services, so that macOS grants Screen Recording and Accessibility to it alone and the
programs in terminals, which inherit Kodosi's permissions, do not get them. The host and the helper
link only with a program signed by their own team, which the kernel names on each Mach message of
the handover, so a program in a terminal that starts the helper or asks for the host's link gets
nothing.

A host of the team can still run with any data folder and sign in to any account, so on a Mac the
helper serves only an account that the person at the Mac allowed in the helper's own alert. The
host names its account with a key over the sign-in server, the account and the account's identity
root, which binds the devices that may watch. The helper keeps each allowed key in the data
protection keychain, under an access group that only the team's signature with its provisioning
profile opens, and until the host's key is there it lists, captures and plays nothing. Only turning
the sharing on asks: the app lets the helper take the front for its alert, whose words come from the
host and whose bundle must be whole on the disk. Any program can start a signed host that asks, but
none can click, so the app vouches for the click: it offers a one-time vouch under a new Mach name,
with a secret that reaches the helper only through the host, and the helper takes it before its
alert shows, each side checking the other's team as in the hand-over. Any other start of a helper
that does not know the key turns the host's sharing off without a question, and the sharing's end, in the app or in the
helper, forgets every key. A helper without the team's signature, which macOS grants nothing of a
released one, serves every account.

On Linux and Windows the helper ships beside the `kodosi` program and runs as the host's child: on
Linux the desktop's screen sharing portal asks the person at the computer once and remembers the
grant, while an X11 desktop, which has no such portal, lets the helper capture through the X server
without asking, as Windows does. A Linux host shares the person's desktop: the one that it runs in,
else the desktop of another program of the same person, so how the host started, by the app or in an
SSH login, does not matter. Another program counts only when its environment names its desktop, so a
server's virtual display is no desktop, and a desktop found in another program brings its session
bus and its login session, whose lock the helper follows. An X server counts only when it runs as
the account, or as root for a login session of the account: on its display, as display managers run
it, or inside the session, as `startx` runs it. So another account's display, which may let anyone
in, never passes for the account's, and the helper connects only to the server that the host found,
through its socket: when that server leaves the display, the helper quits, and the host looks for
the account's screen again. The host offers the sharing on an X11 desktop that such an X server
runs, and on Wayland where the portal shares the screen and takes input; it never shares the X
server that a Wayland desktop runs for its X11 programs. An account with no display gets its
installed desktop on a virtual screen instead: when a device opens the screen, the host starts the
desktop that the person chose at a sign-in screen, else the account's own X session, else an
installed X11 desktop, a light one first, on an Xvfb server, through the distribution's `Xsession`
as a display manager does. Nobody sits at a virtual screen, so nobody at the computer allows it, the
helper shows no notice and follows no lock there, and it gives the owner's devices no more than the
account's terminals do. Only a viewer starts it, never the computer's own settings. A script runs
the X server, and the desktop as a systemd service of the account with a message bus and a runtime
folder of its own: the desktop gets the account's environment from systemd, without the identity of
another session, and what it starts at runtime, such as agents, mounts and the settings that it
hands on, stays inside the virtual screen. The script watches a pipe from the host. The virtual
screen outlives the helpers that show it, so a helper that starts again finds its apps open. When
the desktop logs out, or when the pipe closes some minutes after the last device stopped watching or
as the host ends in any way, systemd ends every program of the desktop, and the script ends the X
server, unmounts what the desktop mounted in its runtime folder, and removes the folder. An account
without a systemd user manager gets no virtual screen, because only systemd ends every program of a
desktop. Only the X server carries a mark that it is Kodosi's, because desktops hand their
environment on to the account's services, so a virtual screen never passes for a display of the
account. An account with a display never gets a virtual screen, and a server with no desktop
installed offers no screen. For a display, the host starts the helper only while the person at the
computer allows the sharing and when they turn it on or, on a Mac, off, which only the computer's
own app does. While anyone watches, the helper shows which devices watch, in the menu bar or the
tray, with a way to stop that turns the sharing off on every canvas. An X11 desktop that shows no
tray gets a notification that stays instead, and where it shows neither, the host's log says so.

One capture serves every viewer of a computer. It shows a display or one window, sized to the view
that the person opened or used last, with as many pixels as that view shows, fewer while a phone
runs hot, and no more than the source has. When a display turns or takes another resolution or
scale, the helper tells its new size. A capture that takes another shape starts again with a
keyframe, and viewers learn the new size with that keyframe, so no picture shows in the other's
shape. A zoomed view asks for only the part it shows, so the part stays sharp, and a device that
does not control the screen shows that part too. The pointer travels apart from the video, as a
position and a shape sent once, so viewers draw it, or use it as their own cursor, without waiting
for frames.

The helper handles what recovers by itself, so viewers see one state and words only when someone
must act. It tells the host when the screen is locked, another account has the display, or the
display sleeps although the helper woke it; meanwhile nothing is captured, and the capture starts
again when the screen comes back. A helper that cannot capture the screen, as on an X server whose
pixels it does not take, says why instead of its hello, and the host's log keeps the reason, as it
does for each new reason that a capture fails. On X11 the screen takes no input where the server has
no test devices. Opening the screen wakes its display, which stays awake while captured. The screen
stays on the canvas while its computer does not share it, so viewers say why and watch again as soon
as it is shared. An agent's window that goes away comes back on the canvas when it returns, unless a
viewer chose another source. Shortcuts go by the letter they type, so they mean the same whatever
the two keyboards' layouts are, and a Command key takes Control's place on computers that are not
Macs. While the person at the computer uses its mouse or keyboard, viewers' input waits a moment.
Text copied on the computer goes to the device in control, and a paste on a viewer gives the
computer that device's text first; the helper leaves alone what password managers mark as private
and does not send text back to where it came from.

A computer's screen belongs to its owner: only the owner's devices list it on a canvas, and only
while the host says that it can share it, which a server without a desktop cannot. The host refuses
anyone else's pipe to it, also in a session shared with friends.

### Video streams

[stream/](../stream/) is a standalone library for live video with no Kodosi imports: the protocol
between a stream and its viewers, the flow control that decides which viewer takes which frame, and
the encoders, chosen at run time from what the computer has (VideoToolbox with Metal conversion on
macOS, VA-API on Linux graphics that encode H.264, OpenH264 elsewhere). The browser engine and
Kodosi Screen encode with it, and the host runs its flow control. libva is loaded at run time, so a
Linux computer without it encodes in software, and a stream whose GPU fails continues in OpenH264.
VA-API also encodes HEVC where the driver reports which coding tools its encoder uses, since the
stream's own parameter sets must name them. On Linux, Kodosi Screen takes the compositor's frames in
the GPU's memory where VA-API can read them there, and the GPU converts, crops and scales each
frame into a picture that the encoder owns before the compositor draws the next one into it; the
pixels never pass through the processor. Computers whose encoder cannot read those frames, and
those that encode in OpenH264, take frames in shared memory.

Each viewer declares the codecs it decodes and which of them in hardware. A stream uses HEVC only
while its source encodes it and every viewer decodes it in hardware, since decoding HEVC in
software costs more than the bits it saves; otherwise it uses H.264, which every viewer decodes.
The Linux and Windows apps decode with the FFmpeg that Qt Multimedia ships, on the GPU through
VA-API or D3D11VA, and draw the GPU's pictures without passing them through the processor.
When the viewers change, the encoder restarts in the new codec with a keyframe, and every frame
names its codec. Pictures are BT.709 limited range, tagged in the stream and converted the same
way by every client. The VA-API encoder writes its own parameter sets and slice headers, so Intel
and AMD drivers tag the colours alike and tell decoders to show each frame as it arrives. A frame
that shows only a part of its source names that part, so a viewer places each frame right while
the part changes.

A stream codes new pictures at its full rate while a viewer acts on it, and at half that rate
while people only watch. Watching then costs each device half the work and gives each frame twice
the bits, and the first act brings the full rate back at once. The capture keeps its rate, since
each encoder codes the newest picture when its time comes.

Encoders sharpen a still picture on their own, with passes that encode it again. On the Mac and
with VA-API the encoder sets each frame's quantizer instead of leaving it to the hardware's rate
control, and lets frames run only a few frame times ahead of the bitrate that the link carries. A
new screen then shows coarse at once rather than sharp a second later, passes sharpen it while the
link has room, and a frame made during the passes never waits long behind them. OpenH264 keeps its
own rate control and spends its spare bits on the same passes.

Slow viewers skip frames and recover on the next keyframe. In an HEVC stream, the encoder also marks
long-term references when every viewer declares that its decoder takes them, since some hardware
decoders freeze on them, and a viewer that missed frames recovers from an anchor: a small frame that
references only marks every viewer acknowledged. An H.264 stream has none. H.264 numbers its frames
in order, so a viewer that skipped frames sees a gap, which its decoder fills with frames that never
existed, and later frames then predict from those instead of the picture that the encoder meant.
While nothing changes, the flow control tells each viewer that has every frame it was sent that
nothing did; a viewer with a frame on its way or a gap hears nothing, since its picture is not the
newest.

The viewer's runtime keeps the rule for frames, once for every app. It reads each frame's header,
hands the app only a frame that its decoder can take, acknowledges each frame, and asks again for a
keyframe while it waits for one. The apps only decode and draw: each gets a stream's frames as
bytes, on a thread of that stream. When a picture waits for a repair for longer than a moment, or
its stream says nothing for a while, the runtime tells the app, which rests on the last picture
until the next frame or until the stream says again that nothing changed. So a picture whose stream
went silent never looks live, and a still screen never rests.

## My notes

[notes/](../notes/) is an independent library with zero Kodosi imports: a Rust crate that keeps
one person's notebook and a web view that edits it. The notebook is split into units (the list of
pages, each page, and each week of days) so that devices exchange only what changed. Every device
keeps the whole notebook on disk, so notes open at once, and what a person writes while the
connection is down syncs when it returns.

The runtime syncs the units through the backend rather than through a host computer, so a phone
syncs notes while every computer is off. Each person has one hidden notes project that only they
belong to. A unit is an encrypted, signed item in that project, replaced under the same
compare-and-swap as project tasks. A device that loses that race merges and tries again: text
merges line by line against the last version both devices saw, a task's checkmark merges
separately from its wording, and when both devices rewrote the same lines the result keeps both
versions instead of picking one. Drawings merge stroke by stroke. When the project has no room left,
the device keeps what the person writes and the view says so. A person who starts fresh can no
longer trust the project that their old identity signed, so the server deletes it with Dosi's, and
each device that they approve again brings its notebook to a new one. The copies meet there without
a version that both devices saw, so they merge against the lines they share, and nothing that
either device kept is lost.

The view is a single static page inside a locked-down webview with no network access, hosted by
every app. Its messages go through the app to the runtime, which answers from the local notebook.
A view sends one edit of a page at a time and names the revision it edited, so the notebook can
merge an edit that crossed a change from another device. When the notebook opens on a new day,
and when midnight passes while it is open, unfinished tasks from earlier days move to that day.

A drawing is a list of strokes in the units of a drawing a thousand wide, so it looks the same on
every screen. A stroke names its tool and color only when they are not the pen's and the ink's,
and a stroke that the lasso moves or recolors comes back under a new ID, so it merges as a new
stroke. Since a stroke never changes under its ID, the view keeps each stroke's shape on the page
and draws again only the strokes that changed, which on an e-paper screen also keeps the rest of
the page from being updated. The view recognizes the pen's gestures, such as a scribble that
erases, itself, the same on every app.

A web view shows a stroke frames after the pen moved. An app on a device with a pen can draw the
strokes itself instead: the view tells it where the pen draws and with what, the app draws each
stroke over the view with the view's own outline while the pen moves, and hands each stroke to the
view as it ends, in the order they were drawn. The view keeps still while the app draws, takes the
stroke as if its own pen had drawn it, and tells the app once it shows the stroke, so the stroke
never blinks or doubles. The marker's see-through strokes stay with the view, which lays them all
in one layer under the pen's.
The Android app does this, and on a BOOX it can let the e-paper panel draw the stroke instead.

## Localization

Each component localizes its own strings. Client apps bundle their own UI translations, while the
runtime marks user-facing strings as English templates with named parameters that each client's
local runtime fills in using the app's language. The `kodosi` CLI, local host internals, and logs
stay in English. Backend error messages stay in English and are matched by the runtime against a
known table of localized templates. Sign-in pages, the account page, and transactional emails live
in the Keycloak theme under [sign-in/](../sign-in/).

## Protocol contracts

The runtime, client apps, and backend share schemas in [protocol/](../protocol/) and the generated
[C header](../clients/apple/Sources/KodosiKit/kodosi_runtime.h); update them together. The backend
advertises its supported API and terminal protocol version ranges. Outdated clients prompt the
user to update, while clients newer than the server report that the server needs an upgrade.
