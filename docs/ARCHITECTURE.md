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

## Hosts, viewers, and clients

Each computer runs one Kodosi host, built from the Rust runtime. The host owns that computer's
sessions and their shells, its device identity and keys, and its part in projects. The desktop
apps and the `kodosi` command are equal clients of the host over a local connection: whichever
starts first starts the host, every client sees each change at once, and a client that falls behind
takes a fresh snapshot instead of stalling.

The iPhone, iPad, and Android apps embed the runtime's viewer build, which hosts no sessions. It
closes its connections soon after the app leaves the screen and relies on push notifications until
the app returns.

Clients draw what the runtime decides. Rules that must behave the same in every app, such as the
layout of the main stage, the view a session opens in, how words read as Markdown, how a picture is
prepared for an agent, and which video frames reach a decoder, live in the runtime, which each app
calls through its C interface.

The backend is a single ASP.NET Core service with PostgreSQL. It stores accounts, metadata, and
ciphertext, connects devices, and relays their encrypted traffic. It reads each session's name,
agent type and reported state, never terminal text.

## Sessions

The computer that starts a session owns its process, its terminal state (kept with Ghostty's VT
library), and the order of its output. Each view gets a checkpoint, then ordered updates with
bounded buffering.

Remote views reach the host over end-to-end encrypted channels, one per view, that the backend
relays. Two devices of the same person that can reach each other move the channel onto a direct
QUIC connection and fall back to the relay without a new checkpoint. Devices of different people
meet only through the backend's UDP relay, so neither learns the other's address. Live video leaves
the ordered channel as QUIC datagrams, so a lost packet delays only its own frame, under a
congestion controller that keeps queues short.

Input whose delivery is uncertain is never replayed, and a stale view never controls a session that
replaced the one it knew. A terminal takes the size of the view that a person used last, a person's
typing takes priority over the `kodosi` command, and terminal traffic goes ahead of canvas traffic.

The host saves each session's state as it changes, so after a restart sessions come back with their
screens and the commands that resume their agents. An agent that an update interrupted continues by
itself; after any other stop it waits for a person. Desktop apps install an update only when the
host says that a restart would lose nothing.

### Status and notifications

A session's status comes from its program's own reports. The host sends only the agent type and the
status to the backend, which passes them to everyone with access. Each device reports whether its
person is present, so Kodosi notifies once, on the device in use, and sends a push notification only
while every device is idle. Opening the session on any device clears the notification everywhere.

### Remote host calls

A device can open the same kind of encrypted channel to the host of another computer of the same
person: to list, install, and update its agents, list its folders, start sessions, change sharing, follow what its Dosi writes
while it answers, and put the computer to sleep. The host accepts these calls only from the person's
own approved devices. A wake signal must come from the sleeping computer's own network, so each
computer learns while awake how it wakes, and the person's devices ask one of their awake computers
on that network to send it.

## Agents and chat

Kodosi works with agents only through their own CLIs and their extension or server interfaces. It
types an agent's command into a shell, gives it a short note and the `kodosi` skills, and leaves
execution, permissions, settings, and conversations with the provider. Whatever Kodosi changes in an
agent's own folders while it runs, it restores when it stops.

The chat is a second view of a session. Each supported agent reports structured events through its
native interface (a plugin, an extension, an app server, or the Agent Client Protocol), and
messages, answers, and stops go back the same way. Kodosi never reads the terminal screen or types
keystrokes for the chat, and keeps no copy of a conversation: when a chat links again, the agent's
interface reads the agent's own record back. Pictures and files travel with messages and stay on the
session's computer, and pictures lose their metadata before they leave a device.

Words from agents and people can come from anyone, so the runtime reads them into the blocks and
runs that clients draw, finds links, paths, and mentions in them, and bounds what a client gets.

## Talking with Dosi

Dosi attachments travel on the selected computer's owner-only encrypted canvas channel. The
computer keeps the file under the owner's attachment directory and acknowledges its content hash.
Pictures lose their photo metadata, as in chat; other files keep their bytes. Only the name and
hash enter the conversation log; the receiving computer resolves
its own path when it starts the turn. No sender-side path or attachment bytes are replayed from
the synced log.

The sending device keeps typed requests for another computer in a private outbox for the
current account. On restart it checks the shared conversation and the current devices before
sending queued messages. If a request might already have reached the computer, Dosi keeps the
text visible for review until it can confirm delivery. Failed messages stay out of the agent's
context. Spoken requests belong to the live talk and are never replayed on restart.

On a phone or tablet, a person can talk with Dosi, their own agent on one of their computers. The
device's runtime runs the whole talk, so that every app takes turns, lets the person cut in, and
speaks in the same way. A voice detector and a turn model decide from the sound when a thought is
finished. Unfinished words and a return to speech give the person more time. A short sound
acknowledges a turn once the runtime accepts it. Cues can play while the voice model loads.
On a slow turn Dosi can announce an active step, then play a quiet repeating sound while it
waits. Each repetition follows playback of the last. Speech takes priority over this sound
and any waiting phrase that has yet to start. A voice model speaks each sentence while
Dosi still writes the rest. The three models run locally on the processor, from files that the app
carries and [TalkModels.lock](../clients/assets/talk/TalkModels.lock) pins. The app feeds the
runtime microphone audio and the system recognizer's words, then plays the sound it gets back
with system echo cancellation.

No audio leaves the device. The person's words go to Dosi as messages, like the ones that they type,
with a mark that makes the host start Dosi's agent with low effort (unless already lower) and point
it to the part of its instructions on answers for the ear. A talk needs no look at the screen: sounds
and spoken lines say what the screen shows, and the app keeps the talk going with the screen off.

### Listening to a call

The Mac app's engine
([Listen](../clients/macos/Listen)) hears the call: a Core Audio tap takes the sound that one app,
or every app but Kodosi, plays, and the microphone is the person's own side. A recognizer on each
side turns the sound into words with their times, between the pauses of the speech, and a speaker
model follows the voices of the other people on the Neural Engine and gives each of their words a
number. In a meeting of one room, the microphone hears everyone, so it is the only side, the other
people's, and the speaker model numbers every voice on it. Both sides count the time of the call from one moment, and silence fills a time in which a
device gave no sound, as while it changes, so that the words of both sides agree in time. The models
are a download at fixed versions, from Hugging Face, into Kodosi's folder, which starts when the
person opens Listen; for languages that they write badly, the engine takes the system's own
recognizer, whose speech assets the same download installs.

The runtime routes meeting controls from a local agent to the Mac app. Only the recording app
feeds words into its transcript. The runtime interleaves speakers by timestamp, removes speaker
echo from the microphone and appends Markdown under `calls/` in the runtime data folder or
Dosi's workspace. It shows the file on the originating canvas and removes empty transcripts.
Stop releases capture before saving. If the write fails, the recording app can retry the
unwritten bytes. If the host has to close the meeting, it tries to save those bytes beside
the transcript as `.md.part` and does not request notes from the incomplete file.

A recording keeps the host awake and defers quiet updates. It ends on stop, app disconnect,
account change, host shutdown or the time or size limit. Replacing the target session or agent
ends its recording without requesting notes. Turning off Dosi ends only Dosi's recording.
When requested, the agent gets a single prompt naming the finished file through its chat queue
or terminal. Speech never becomes terminal input.

## Canvas

The host keeps each session's canvas: the files that the agent shows, a shared browser, and, on a
computer that shares it, its screen. The canvas syncs with the session's state locally and over the
session's encrypted channel to other devices.

Dosi's canvas is the canvas of a session of Dosi's own: one on each computer where Dosi is on, with
a canvas and no terminal. The backend knows which session it is, gives it only to its owner's
devices, and keeps it out of sharing, projects, and the limit of sessions. It is not in the list of
sessions: the apps show it with Dosi's conversation. Its channel is the channel of any session, and
carries what the canvas shows and no terminal picture.

Dosi's conversation, `SOUL.md`, and `MEMORY.md` are encrypted items of a hidden project that only
its owner belongs to, so they reach each of the owner's computers through the backend, which cannot
read them. `MEMORY.md` is capped at 200 lines and 12 KB, ignored from devices that have left the
account, and passed directly into Dosi's agent instructions on startup alongside `SOUL.md` and the
skill index. The person has one conversation, and the host decides when the agent's own conversation
under it starts again. After eight hours without provider work on that host or 4 a.m. local time,
including while it slept, the next turn starts fresh with the memory and the last messages. An
answer already in progress finishes first; missed nights never start extra agent turns.

### Live documents

[libs/documents/](../libs/documents/) is a standalone library. On the host, one task owns each open document
and applies edits in order. There is no CRDT: an edit that crossed another is rebased by its client
and sent again, and the host applies each batch at most once. The host also merges changes that other
programs make to the file. The editors are a static page in a locked-down web view without network
access, and nothing in them evaluates text as code. Agents edit through the same path with
`kodosi doc`.

### Shared browser

[libs/browser/](../libs/browser/) is a standalone library. The host runs one offscreen Kodosi Browser
(Chromium through prebuilt CEF) per session, which it downloads from a signed feed and links over a
versioned local protocol. A local view composites the browser's layer directly on Mac or reads
a pair of BGRA buffers from an anonymous engine mapping on Linux and Windows. Only the local
view receives the engine's process and mapping identifiers. Other views and local views without
a usable layer share one video stream. The agent drives its window through `agent-browser`, limited to
that session's tabs. Private sessions share one profile and the computer's ad-blocker settings, while each shared session
gets its own throwaway profile and isolated ad-blocker state.

### Screens

[libs/screen/](../libs/screen/) is a standalone library. Kodosi Screen is a child helper program
(`kodosi-screen`, in `Contents/Helpers/` on a Mac and next to `kodosi` on Linux and Windows) that
captures the screen and plays viewers' input over pipes from the host. Only the owner's devices ever
see a computer's screen. A Linux account without a display can get its desktop on a virtual screen,
which only the owner's devices start.

### Native app tools

The [session host](../runtime/src/desktop/) matches `kodosi desktop` to the running terminal
or Dosi process in a private session. `use` resolves a window by app, title or a reference
bound to the native window and process lifetime. An ambiguous name returns no target. The
canvas carries a revision, not the window list, tool results or video.

The calling agent chooses the destination. `desktop spaces` lists online computers on the
same account. `windows` and `use` accept `--computer`; without it they use the active target's
computer or, before selection, the session host. There is no saved destination.
A [window route](../runtime/src/desktop/host/remote.rs) binds the caller
and viewer to an authenticated device call. The destination resolves the window and
checks each operation. A separate call for video must match the
control link's device and run. Both pass through the session host. Neither a lost link nor an
unavailable destination changes the target to a local window or a whole screen.

The app starts `kodosi-desktop` over private pipes. Only this [worker](../libs/desktop/worker/)
links the pinned Cua Driver SDK. Its bounded session covers one process and native window.
The [desktop library](../libs/desktop/) carries typed observations, actions and receipts. The
host retires the writer generation before draining native work. A missing stop acknowledgement
prevents handoff. Direct input interrupts the agent. Resuming starts a new worker and invalidates
the old references. Physical input at a routed destination ends that run: the person there has
no local session to resume, and a watcher cannot resume on their behalf. Neither choosing a
window nor operating it calls another model.

While the agent decides, the destination checks the selected window's accessibility data.
These checks take no screenshots, send no control text and do not extend the session.
A change invalidates the agent's references even if the window later looks the same.
The worker checks again before input. A pixel click or drag also requires a fresh image
that matches the window image the agent requested.

On macOS the agent waits briefly for the user before a pixel gesture, a menu action or input
to the front app. It can still operate controls in the background without taking focus.
The worker reads button state and time since input, not keystrokes. Takeover skips this wait.

The [CLI](../runtime/src/cli/desktop.rs) can run a [batch](../libs/desktop/src/batch.rs) of
up to eight preselected steps. It sends ordinary operations, checks each effect and uses
the returned observation to resolve the next control. A pause, missing match or uncertain
result stops the batch. It never replays or rolls back input.

Kodosi Screen captures the same window only when an owner watches. The private pipe reuses the
stream encoders and viewers. It separates video sizing from input, has no clipboard, and never
falls back to a display. ScreenCaptureKit, Windows Graphics Capture and X11 Composite provide
window surfaces. A Wayland portal stream without a matching native identity is not a target.
The first press reserves a writer generation. The viewer's seat holds the gesture until the
helper acknowledges the change and the viewer presents a fresh frame. Hover never requests input.
The helper plays real input through the system, so it first asks the system which window is under
the point, or has the keyboard. A press brings a covered window to the front. If that fails, the
control pauses and nothing is played.

### Takeover

The owner can start Takeover on the front app on a Mac or on an existing window. The first
path binds a process and window directly, without an agent run to start or resume. The second
isolates the owner's commands from the interrupted agent's references. Both use the same
native worker and Kodosi pointer as the CLI.

The [native host](../runtime/src/desktop/host/live.rs) interprets both typed instructions and
final speech. A partial transcript can warm a window read but cannot authorize input. An exact
match needs no model. The owner can resolve other phrases with Foundation Models on the Mac or,
by choice, [Copilot Decisions](../runtime/src/agents/decisions.rs) on the session host. The
matcher receives only the target phrase and eligible labels, never the text to type into a field.
The host binds the action to that observation, rechecks the control's identity and consumes its
reference once, within eight seconds.

### Video streams

[libs/stream/](../libs/stream/) is a standalone library for live video: the protocol between a stream and its
viewers, flow control, and encoders chosen at run time from what the computer has. Each viewer says
what it decodes, and a stream uses HEVC only while every viewer decodes it in hardware, and H.264
otherwise. The viewer's runtime keeps the rules for frames, so the apps only decode and draw.

When a viewer requests exact color, the sender tracks stationary areas separately from motion.
On a Mac, Metal compares screen captures and leased browser surfaces during conversion.
ScreenCaptureKit can shift colors by one level across a page and then reverse the shift.
Kodosi rechecks these scattered changes so that typing one word does not resend the page.
On Linux, compatible H.264 hardware can improve still areas in the video itself while the exact
pixels are on their way. The encoder reads original colors before returning a mapped surface
to PipeWire. Scaled or unsupported layouts use shared RGB memory instead. The video and
correction workers share one immutable pixel snapshot.

Captures with the original colors use the Selkies still-tile format inside the encrypted stream,
not a separate desktop server. Each viewer's receipts and link rate bound the optional PNGs in
flight. Video goes first and has its own reference slots. An early tile waits for the decoder to
accept its frame. A busy display delays further tile receipts without blocking video. Every frame
carries its invalidations: the runtime clips an overtaken tile around newer edits and drops it on
a resize or source change.

## Notes

[libs/notes/](../libs/notes/) is a standalone library for one person's notebook. Every device keeps the whole
notebook, and the runtime syncs it in small units through the backend rather than through a
computer, so a phone syncs while every computer is off. The units are encrypted items of a hidden
project that only that person belongs to, and a device that loses a race to write one merges and
tries again, so nothing that either device wrote is lost. The editor is a static page in a
locked-down web view. On the device it sends changed text ranges, strokes and attachment
references against a known revision, not the whole page. The notebook saves the edit and its
receipt together before answering. If it no longer has the revision, it returns the current page
so the editor can reconcile its draft rather than applying a range to different text.

The pencil module produces a path-only `.ink.svg` preview. When the person picks a drawing from
their own canvas, the runtime reads that revision and the editor copies its curves and fills into
the sketch, below the pen strokes. Neither the source program nor SVG markup runs in the notebook.
Ordinary images remain attachments; `file:<id>` in the ink map holds only their annotations.
The `page:` layer holds the paper and freehand marks without adding blocks to Markdown. A mark
anchored to a paragraph stores its vertical offset from that Markdown row. Text edits move the
anchor, not the points, and each view projects it onto its own layout.

The notebook packs stroke samples as binary deltas. A page keeps a short tail of new ink and
ordered ranges into immutable blocks. Each block is saved and synced before the page that names
it. A receiver keeps the last complete page visible while waiting for missing blocks. Erasing
changes the ranges, not the blocks; a block can be retired only when no saved revision,
pending merge or unanswered write still needs it.

The notebook belongs to the device, not to the sign-in. The runtime keeps one open whatever the
sign-in does and gives the apps a name for it, which each page sends back with what it writes, so a
page never writes into a notebook that opened after it. On one device each account has a notebook
of its own, which syncs only while that account is approved there, and the notebook that no account
owns merges into the first account that syncs there.

## Projects

Devices encrypt and sign project messages, tasks, and repository links. The backend stores the
ciphertext, orders it, and tells members when something changed. Repository actions run on the
person's computer with their own Git or CLI credentials. See [Security](SECURITY.md) and the
[encryption design](CRYPTOGRAPHY.md).

## Localization

Each part localizes its own strings. The runtime gives clients English templates with named
parameters, which each device fills in its language, while the `kodosi` command and logs stay in
English. The backend's refusals stay in English, and the runtime maps them to translated texts.
Sign-in pages, the account page, and emails live in [server/sign-in/](../server/sign-in/).

## Protocol contracts

The runtime, clients, and backend share the schemas in [protocol/](../protocol/) and the runtime's C
header; change them together. The backend advertises the versions that it supports, so an outdated
app asks to be updated and a newer one says that the server needs an upgrade.
