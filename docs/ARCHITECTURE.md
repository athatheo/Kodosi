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

Each computer runs one Kodosi host, built from the Rust runtime. The host owns that computer's sessions and
their shells, its device identity and keys, and its part in projects. The desktop apps and the `kodosi`
command are clients of the host over a local connection: whichever starts first starts the host, every
client sees each change, and a client that falls behind takes a fresh snapshot instead of stalling. Some
things only an app may do, such as letting somebody in.

The iPhone, iPad, and Android apps embed the runtime's phone build, which hosts no sessions. It
closes its connections soon after the app leaves the screen and relies on push notifications until
the app returns.

The Android app has one `AppModel` for as long as its process lives. It owns a store for each part,
gives every event to the store that it belongs to, and empties the stores when the account changes.
Pages draw a store's state and keep only what belongs to the page itself. What a person asks for goes
on when they leave the page, and its answer is handled where it was asked. `Pages` knows where the
person is, `Home` draws the places, and `ui/` holds one of each control.

The Mac and the iPhone app share [clients/apple](../clients/apple). `KodosiBridge` holds most of the stores,
and `AppCore` gives each event to the one that it belongs to. `KodosiDesign` holds the controls, the chat,
the canvas and Dosi's thread. `KodosiTerminalSessions` keeps a terminal's screen, typing and focus in one
place, and a new run of a session gets a new terminal. `KodosiApp` holds `AppCore` and what both apps know
and do alike: starting a session, projects, account and devices, people, notices, and what stands in place
of a session. Each window puts the core and its shared stores into the environment in one place, and a view
takes the store that it shows, or the app when it needs more. The apps add their windows and pages. An
answer is handled where the question was asked, and a page shows beside it what runs and what failed.

The Linux and Windows app has one line to the runtime, its `CommandSink`. An answer goes to the code
that asked, once, and a question fails by itself when its answer was lost or the account changed. Each
event has one model that hears it. The models in `presentation/` keep what the runtime said and where
the person is in the window, and QML reads them as `Models.<name>` and keeps only what belongs to a
view. `terminal/` draws terminals,
`canvas/` the pictures of the browser and the screen, and `platform/` holds what Linux and Windows do
differently. The folders say which files belong to a part of the build.

Android, Linux and Windows draw their terminals themselves. What they do alike with one, such as opening a
checkpoint, its colors and its limits, is in [clients/terminal](../clients/terminal).

What a person types at a session that they picked, before it has the keyboard, waits for it. It goes in as a
whole or not at all, and the end of a line whose start came too early does not go in either, because half a
command could still run ([TypeAhead.swift](../clients/apple/Sources/KodosiApp/Sessions/TypeAhead.swift),
[TypeAhead.cpp](../clients/qt/src/presentation/sessions/TypeAhead.cpp)). The same is true of a line that the
person types while a session takes no keys because its connection is gone. On Android such a line waits
until the person has read it again.

Clients draw what the runtime decides. Rules that must behave the same in every app, such as the
layout of the main stage, what a device shows of a session's canvas, the view a session opens in, why
a person cannot use a session now, how words read as Markdown, what a step of an agent or Dosi says,
how a picture is prepared for an agent, and which video frames reach a decoder, live in the runtime.
Each app gets them in its events or calls its C interface.

An app and its runtime talk through that C interface: a command is one question with one answer, and
events tell what changed. A chat, a file, the browser, a screen and the marks that people draw say much in
both directions, often to a session on another computer, so each of them has a line of its own through the
interface, a pipe. `pipe.open` names the session and the thing. Its frames go as bytes, without the way
through JSON: the app gives one with `kodosi_pipe_send`, and what comes for the app has its place among
the events, in one queue that the runtime keeps until the app has read it
([events.rs](../runtime/crates/kodosi-ffi-c/src/events.rs)). The app opens a pipe that breaks again
([PipeLink.swift](../clients/apple/Sources/KodosiBridge/Runtime/PipeLink.swift),
[PipeLink.kt](../clients/android/app/src/main/java/com/kodosi/mobile/runtime/PipeLink.kt),
[Pipes.cpp](../clients/qt/src/presentation/Pipes.cpp)). Pictures and sound take calls of their own,
straight to what decodes them.

The backend is a single ASP.NET Core service with PostgreSQL. It stores accounts, metadata, and
ciphertext, connects devices, and relays their encrypted traffic. It reads each session's name,
agent type and reported state, never terminal text.

### Inside the runtime

The runtime, each session, each canvas, each chat and each connection is one task that owns its state alone.
Others hand it steps, which run one at a time, those of one line in the order they arrive. The sign-in,
window control and the launcher answer many at once, so each of them is a shared object with a lock. Work
that takes time runs beside the task and comes back to it as a step, so what follows from the work stands
where the work starts ([steps.rs](../runtime/src/steps.rs)). The identity of what was asked travels with the
work, and an answer for something that was replaced meanwhile goes nowhere.

The runtime is made of parts ([runtime.rs](../runtime/src/runtime.rs) names those that both builds have,
`computer.rs` and `phone.rs` beside it the others). A part is one type in a file of its own, with private
data and the rules about it: who uses the runtime, what they have open, the views of sessions elsewhere, the
requests that change access. It never calls the runtime. It answers with what follows, and the runtime does
that: it takes what comes in, lets the parts change, and tells who has to know. The parts stand by subject:
the [sessions](../runtime/src/runtime/sessions), the [person](../runtime/src/runtime/person) who is signed
in and what is theirs, who may do what ([sharing](../runtime/src/runtime/sharing)), and the chats, files,
marks, browsers and screens that an app has open ([pipes](../runtime/src/runtime/pipes)). Every command
starts in [commands.rs](../runtime/src/runtime/commands.rs), which does it or passes it to the table of
the computer, the phone or the server.

What several parts use has a file of its own beside them in `runtime/src`: IDs, limits and their checks,
errors, the clock, paths of any system, files that people send, the pipe, small files that are saved soon
after a change, the words for what an agent does, the manuals for agents. So no part looks into another one
for them. A part also keeps the types of its subject, and the contract with the apps is put together from
those.

There are two builds. `host` is a computer: it runs sessions, agents and the canvas, and serves the apps and
commands on it. `phone` only views other computers, and talks with Dosi. What only one of them has stands in
[computer](../runtime/src/runtime/computer) or [phone](../runtime/src/runtime/phone), and outside the
runtime's own folder in a folder `host`; everything else is the same code. Each build keeps it in one value,
`Here`. Only the files of its own folder can name what is in it: its tools, the table of its sessions and
its parts. The rest of the runtime asks through functions that both builds have. A session has one interface
([terminal.rs](../runtime/src/terminal.rs)), wherever it runs. What this device knows of a session on
another computer comes from three sources: the server's list, what the session said last, and the view that
follows it. For a session here there are two: what it said last, and what this computer decided about it,
such as its name and who else has it. Its entry in the list is stored nowhere. It is put together from them
each time, in one way for both ([entry.rs](../runtime/src/runtime/sessions/entry.rs)).

Clients send commands and hear events. Both are typed in the runtime ([protocol](../runtime/src/protocol)),
and their contract file is written from these types. A command that finds no room is refused at once as
busy, and one that was taken waits for its turn. It ends in one of three ways: it worked, it worked and
brought something back, or it failed with words for the person and what the failure means. What an app only
tells, such as what is on its screen or that a person is at the keyboard of a session, has no answer. News
go to every client, an answer only to the one who asked, a question about access only to the apps, and the
frames of a pipe only to who opened it. What the server tells, and what a command changed
there, comes to the runtime in one line and in its order, and an answer comes after the news of what it did
([backend.rs](../runtime/src/runtime/backend.rs)). So a client takes the news as they come.

What belongs to a sign-in is one object ([account.rs](../runtime/src/network/backend_client/account.rs)):
its pass, the identities and projects that it read, the sessions that it shares and the views that it
opened. A sign-out ends this object and puts a new one in its place, so what still runs for the old account
writes into an object that nobody reads. Only what this device trusts stays, saved for each account: its own
keys, the identities of people, the signed friend list and the devices that are blocked.

The pass ([pass.rs](../runtime/src/network/backend_client/pass.rs)) holds the tokens, and nothing else does.
Every question to the server that needs the sign-in goes through it. It is renewed before it ends, and when
the server refuses it the question goes out once more with a new one. Whoever hears that the sign-in is over
(the sign-in service renews it no more, the account is deleted or banned) says so to the pass, and one loop
ends it. After a sign-in that ended by itself, the same person finds the sessions shared as before. After a
sign-out they are shared with nobody.

Where a sign-in is, step by step, is one value that the runtime works out and tells whole
([sign_in.rs](../runtime/src/runtime/person/sign_in.rs)): the page to open, the code to show, what this device
waits for, or why it did not work, in words for the person. An app shows it and keeps none of it. It asks
for the next step with a command and does not look at how that ends, because the state says so. A page where
a code is typed belongs to the `kodosi` command that started the sign-in: it stands in a place of its own, no
app opens it, and only that command prints it.

## Sessions

The computer that starts a session owns its process, its terminal state (kept with Ghostty's VT
library), and the order of its output. Each view gets a checkpoint, then ordered updates with
bounded buffering. The runtime also knows how a dark and a light terminal look
([colors.rs](../runtime/src/terminal/colors.rs)): programs that ask hear the colors that every app draws.

Remote views reach the host over end-to-end encrypted channels, one per view, that the backend
relays. Two devices of the same person that can reach each other move the channel onto a direct
QUIC connection and fall back to the relay without a new checkpoint. Devices of different people
meet only through the backend's UDP relay, so neither learns the other's address. Live video leaves
the ordered channel as QUIC datagrams, so a lost packet delays only its own frame, under a
congestion controller that keeps queues short.

What a person types into a session of another computer is one line for each view
([typing.rs](../runtime/src/network/terminal_connections/typing.rs)). It outlives the connection: a new one
asks the session how far it has the line and sends what follows, so a short loss of the network costs no
words and repeats none. All that the runtime took waits there, so it goes in as a whole or not at all. An
app keeps only what the runtime had no room for yet. The first second of a loss does not show at all. Then
the session says that it reconnects, and the person can type on. After ten seconds typing ends, words that
still wait do not go in any more, and the person hears so. The first word that waits decides that for all of
them, by a clock that also counts the time that the device slept. What the person types on without a pause
belongs to the words before it and does not go in either. A stale view never controls a session that
replaced the one it knew. A terminal takes the size of the view that a person used last, a person's typing
takes priority over the `kodosi` command, and terminal traffic goes ahead of canvas traffic.

The runtime puts the list of sessions together ([catalog.rs](../runtime/src/runtime/sessions/catalog.rs)),
and the apps draw it as it comes: the computers and their folders
([groups.rs](../runtime/src/runtime/sessions/groups.rs)), the order that the person gave them
([order.rs](../runtime/src/runtime/sessions/order.rs)), a name for each computer that no other one of the
same person has, and the sign that each session carries. The list also says whether a session is missing. It
is complete once the server named all sessions on the connection that this device has now. No app asks for a
list by itself: with each new connection the runtime reads the sessions, friends, devices and projects anew,
after that the server tells every change, and an app that starts gets the last of each. A session that is
new, closes, moved or came back shows at once. The rest waits up to a quarter of a second, or goes along
with one of those. The title of an agent at work changes many times a second, so for a title the runtime
does not even put the list together more often than that.

An app says what it has on its screen: the sessions, the conversation with Dosi, the project whose chat
shows down to its end, and whether the person has the app before them. From that the runtime alone knows
what the person has seen of the sessions, the conversations and the project chats. What is new on a canvas
each app marks for itself. What comes back on a canvas with its session after a restart is new to nobody,
and the computer of the session says so.

The host saves its list of sessions as it changes and their screens when it stops, so after a restart
sessions come back with their screens and the commands that resume their agents. After a crash they come
back with empty screens. An agent that an update interrupted continues by itself if the host is back within
ten minutes; after any other stop it waits for a person. Desktop apps install an update by themselves only
when the host says that a restart would lose nothing. A person can restart at any time.

### Status and notifications

A session's status comes from its program's own reports. The host sends the agent type and the status to the
backend, with the kind of wait, the number of helpers and, for the owner, the number of the agent's account.
The backend passes them to everyone with access. Each device reports whether its person is present, so
Kodosi notifies once, on the device in use, and sends a push notification only while every device is idle.
Opening the session on any device clears the notification everywhere.

A terminal keeps one record of what it says about itself: its program and settings, title, folder,
status, canvas and viewers. The host reads this record for its own list of sessions, and the same
record goes to viewers on other devices. The terminal only says that the record has news.

### Remote host calls

A device can open the same kind of encrypted channel to the host of another computer of the same person: to
list, install, and update its agents, list its folders, start sessions, change sharing, follow what its Dosi
writes while it answers, and put the computer to sleep. The host accepts these calls only from the person's
own approved devices. A wake signal must come from the sleeping computer's own network, so each computer
learns while awake how it wakes. A device on that network sends the signal itself, and asks all awake
computers of the person to do the same.

## Agents and chat

Kodosi works with agents through their own CLIs and their extension or server interfaces, and reads some
files that they keep, such as the saved conversations of Claude and Copilot. The form of Codex's files
changes with its versions, so its own server tells its conversations and runs only for each question.
Kodosi types an agent's command into a shell, also to go on with a saved conversation, gives it a short
note and the `kodosi` skills, and leaves execution, permissions, settings, and conversations with the
provider. Whatever Kodosi changes in an agent's own folders while it runs, it restores when it stops. One
line stays: the leave that lets Copilot load Kodosi's extension in a folder without a question.

What a computer knows about an agent stands in one description for each agent
([known](../runtime/src/agents/host/known)): how it is installed and updated, the words that start it in
each mode and how to read them back, the lines that change it while it runs, how it comes back to a
conversation, its models, its plan, how it gets the note, and what it needs in its own folders before it
starts. The [launcher](../runtime/src/agents/host/launch.rs) is the only part that asks the agents' programs
and the shell for them. The chat, Dosi and Decisions start such programs for their own work. The launcher
keeps each answer until the answer is old or the program changed, and everybody who asks at the same time
gets the same one. A new agent is one more description, beside its names in `Agent` and what it lets change
in `AgentLive`. Each app adds its name, its sign and color, and one sentence on what Auto means for it. An
agent with a chat also needs an adapter, a program with another name than its command a rule in
[kodosi-pty](../runtime/crates/kodosi-pty/src/lib.rs), and the server its name for push notifications.

An app gets all of it with one question to the computer that has the agents, be it its own or another
one: `agents.read` ([look](../runtime/src/agents/host/look.rs)). The question says what the open pages
show, such as the models of one agent or the plans of all. The first answer comes at once with what is
at hand, and each later one when something is new. Meanwhile the computer reads what is missing, and
when somebody starts to look also what is old. The app keeps one such question open while a page shows
agents, and draws the last answer. A choice shows at once and stands until that computer has it.

The chat is a second view of a session. Each supported agent reports structured events through its native
interface (a plugin, an extension, an app server, or the Agent Client Protocol), and messages, answers, and
stops go back the same way. Kodosi never reads the terminal screen for the chat and keeps no copy of a
conversation: when a chat links again, the agent's interface reads the agent's own record back. Pictures and
files travel with messages and stay on the session's computer, and pictures lose their metadata before they
leave a device. Kodosi types for the chat in two cases only. Claude names whoever submits a prompt as its
author, so the plugin puts what a person sends, words and commands alike, into Claude's own prompt box and
the terminal gives the Enter. Claude's own events then say what it has taken up. And a new model for Codex
is a line in its terminal.

One task owns the chat of a session ([room.rs](../runtime/src/chat/host/room.rs)). The agent's link, the
people who look at it, and the runtime hand it steps, which run in the order they arrive. The links that
Claude and Copilot load are in [links](../runtime/links). The host hears them, and the server of Codex, in
[link](../runtime/src/chat/host/link.rs), and an adapter for each agent only translates
([agents](../runtime/src/chat/host/agents)). A question holds what the agent hears for each answer, so it is
answered once and closes with its conversation. An app says which option the person chose by its place, or
sends the person's own words, because each device shows the words of Kodosi in its own language. What comes
with a message stands in lines of Kodosi below the words: files and pictures, the sessions that they name,
and the note that a question is about. The agent reads all of it. The chat reads those lines back from what
the agent keeps and shows them apart, also in the conversations that a person can resume, and what it folds
away can be opened. No agent keeps who wrote a message. When a visitor sent it from the chat, the host notes
that under the name that the agent has for the message ([senders](../runtime/src/chat/host/senders.rs)), so
a new start does not forget it. All other words count as the owner's, also what a visitor typed in the
terminal, and in somebody else's session the viewer's runtime says so. Antigravity does not name messages,
so after a new start all of them count as the owner's. A message waits in one queue until the agent has read
it. A link lets go of what still waits there when its conversation ends, so it goes into no later one. If
the agent leaves in between, the message returns to its sender as unconfirmed and does not go out again. One
that its sender took back goes nowhere, also when it comes later than the news of that. The host knows what
the viewers have, and derives each update from that and from the chat as it is.

The host turns an agent's history and its live events into one ordered view, and decides which items
belong together, where each answer ends and which steps need attention. Dialogue and the previews of
steps have separate limits: when the previews fill theirs, the host lets go of old output before it
removes a step. Only the newest page of the history can recover an active turn. Older pages cannot
reopen an approval or send input. As a reply grows, the host sends just the new words. After a gap
the viewer takes a fresh snapshot.

Each client owns its scroll position, expanded details and editor. A provider question has a
separate reply, not a replacement for the message draft. If the question is still open after
reconnecting, the person checks the answer before sending again. The client never retries it
on its own.

What a person wrote for somebody else and has not sent has one owner, the runtime of that device. It keeps
the words for each conversation, each project, Dosi, the marks on a canvas, the first prompt of a new
session and the message box that a phone has under a terminal. A client shows them in a text field and
hands over every change. The runtime also has the rules: how dictated words join the ones that are there,
what stays after a send, and when a slash is no command. A client says that a message has the words of a
box, and the runtime lets them go when the agent, the project or Dosi has it. A message for a project
leaves the box at once, so until it is there the runtime keeps the next words below it. The device keeps
up to 32 drafts with 160,000 letters in total. One draft has up to 100,000 with its quote. A longer one
leaves the last copy that fits, and the person hears that once.

A message on its way waits in the runtime until the chat says that it has it. If the connection falls, the
message goes out again over the next one. Its number comes from its words, its files and the turn in which
it was written, so a second try, also after a restart of the app, is the same message, and the host takes it
once. The turn ends when a message arrived or the person emptied the draft. Only after a minute without a
connection, or longer with large files, does the person hear that it did not go out.

Words from agents and people can come from anyone, so the runtime reads them into the blocks and
runs that clients draw, finds links, paths, and mentions in them, and bounds what a client gets.

## Dosi

Dosi's chat ([chat.rs](../runtime/src/dosi/chat.rs)) and a talk
([talk.rs](../runtime/src/talk.rs)) have no task of their own. What happens changes them,
and they say what they want done: tell the apps, write to the log, read it, speak. The runtime does
that in one place after each of its steps. A request to another computer is an item of the chat that
knows how far it got. On a computer the engine ([engine.rs](../runtime/src/dosi/engine.rs)) owns the
chat, the one turn that runs and the one agent that works on it. Their deadlines are theirs, so
nothing that was replaced can end or answer what came after it.

The host keeps one provider process for up to ten idle minutes. Claude Code uses streaming
JSON, Copilot CLI its stdio server and Codex a private app-server. A turn that arrives during
startup waits in the engine until the provider is ready. Once the prompt goes into the pipe,
an uncertain reply cannot trigger another submission. The first visible words go straight to
the apps. The engine batches later fragments for up to 80 ms and sends withdrawals to devices
following the turn. Only settled messages enter the shared log.

Dosi's conversation, `SOUL.md` and `MEMORY.md` sync through an encrypted, owner-only project.
The backend cannot read them. The runtime rejects memory from devices that have left the
account and limits memory to 200 lines and 12 KB. It supplies both files and the skill index
to the agent at startup.

Only the server retires a Dosi project left by a previous identity. A failed verification
on a client never authorizes replacing it. When the server reports that a pinned project
is gone, the device looks up the current destination once more and verifies it as usual.

When the destination changes or its history moves backwards, the device keeps one previous
private log for that account. It remains readable while the new history loads, even across
a restart. Only the new log can supply context to a new turn. A cached conversation doesn't
hide a sync failure or prevent the person from queuing a message offline.

Each host starts a fresh provider conversation on the next turn after eight hours without
provider work or after 4 a.m. local time. It carries over memory and recent messages. An
answer in progress finishes first. Sleeping through several nights causes a single restart.

The runtime lays the conversation out in lines for every app
([rows.rs](../runtime/src/dosi/rows.rs)): replies, work, files and unanswered questions. A line
names its items by their ID, and says what of them is on Dosi's canvas now. The canvas itself tells
the engine which files a step shows, because no command says so for sure. Only the lines that
change go out again, so an answer that grows sends none. Date labels, menus and other presentation
stay native.

Beside the conversation the runtime tells how Dosi is, in one small value
([status.rs](../runtime/src/dosi/status.rs)): the turn that runs, the face, the line beside it, the
open questions, the mark for news and whether a message can go now. The apps only draw it. The mark
shows on the device where the person spoke last, until they look at the conversation there.

Dosi attachments travel on the selected computer's owner-only encrypted canvas channel. The
computer keeps the file under the owner's attachment directory and acknowledges its content hash.
The words follow only while the conversation and the canvas are still the ones that they were for.
Pictures lose their photo metadata, as in chat; other files keep their bytes. Only the name and
hash enter the conversation log, never a path of the sender or the bytes. The receiving computer
finds its own path when it starts the turn.

The sending device keeps typed requests for another computer in a private outbox for the current
account. On restart it checks the shared conversation and the current devices before sending queued
messages. If a request might already have reached the computer, Dosi keeps the text visible for
review until it can confirm delivery. A turn elsewhere counts as over when nobody heard of it for
ten minutes and the log knows no more of it either. Failed messages stay out of the agent's
context. Spoken requests belong to the live talk and are never replayed on restart.

### A talk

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

With on-device speech no audio leaves the device. The person's words go to Dosi as messages, like
the ones that they type, with a mark that makes the host start Dosi's agent with low effort (unless
already lower) and point it to the part of its instructions on answers for the ear. A talk needs no
look at the screen: sounds and spoken lines say what the screen shows, and the app keeps the talk
going with the screen off.

### Optional Soniox speech

The device in use connects directly to the selected Soniox region. The key comes from a single
signed, encrypted settings item in its own owner-only project, never from the session or the agent.
Only the app can change it or open streams. Clients see the enabled state, region, voice and
revision, not the saved key. A speech request pins the revision at start. A change stops cloud
streams rather than moving a running local recording to another processor.

The runtime sends only the originating app its dictation or playback frames. For a dropped
[transcription stream](https://docs.soniox.com/stt/rt/stream-reconnect) it keeps a bounded
in-memory queue and resumes in the same region. The server's request count determines what to
resend; response sequence numbers prevent duplicate words. Stopping a recording drains its final
words. Cancelling instead closes the stream normally so it doesn't wait for a reconnect.

For a mobile talk the same mic samples feed local voice detection and live transcription. Soniox
marks the end of a thought instead of the local turn model. Synthesis starts over a warm connection
while the agent writes. [Agent text](https://docs.soniox.com/stt/rt/agent-text-input) follows
the timed audio, not the faster text coming from the agent. An interruption invalidates queued
audio immediately. The runtime cancels the synthesis stream and waits for
[termination](https://docs.soniox.com/tts/rt/termination) before reusing the connection.

### Listening to a call

The Mac app's engine ([Listen](../clients/macos/Listen)) hears a call on two sides. A Core Audio tap
takes the sound that one app, or every app but Kodosi, plays. The microphone is the person's own
side. In a meeting of one room the microphone hears everyone, so it is the only side. Both sides
count the time of the call from one moment, and silence fills a time in which a device gave no
sound, as while it changes, so their words agree in time.

A recognizer on each side turns the sound into words with their times, between the pauses of the
speech. On the side with the other people, a speaker model follows the voices on the Neural Engine
and gives each word the number of its speaker. The models are a download at fixed versions, from
Hugging Face, into Kodosi's folder, which starts when the person opens Listen. For languages that
they write badly, the engine takes the system's own recognizer, whose speech assets the same
download installs.

A Soniox meeting skips these downloads. The same capture and clock feed one stream per side, and
only the side with the other people asks for speaker labels. Final words and the confirmed audio
position go to the same ordered transcript writer. A failed stream suppresses automatic notes.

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

The host sends canvas state over the session's encrypted channel. A regular session can show
files, a shared browser and its host's screen. Dosi has one canvas per enabled computer. Its
session has no terminal, is visible only to the owner's devices and appears with the Dosi
conversation. The backend excludes it from sharing, projects and the session count.

[One task](../runtime/src/canvas/host/task.rs) owns the files, the mark on the screen and the browser's
state. What takes longer, such as an agent's browser command, runs in the future of who asked, with
the window that the task gave out for it.

An app draws a file as a picture or as a page. For Markdown, text and SVG the host writes that page
itself, so every app shows them alike.

### Code on desktop

The [Code view](../libs/code/views/) loads only in a desktop app that opens Code. It uses
a sealed local page, with WebAssembly for its bundled syntax highlighter. A file or patch
is data, never a web page. A person chooses between a directory tree and the Git history
and reviews one file at a time. Ordinary files keep their selection while scrolling. Large
sources fall back to plain text. A file that can be written opens as the editor, which
draws only the rows near the screen.

A [Code pipe](../runtime/src/code.rs) carries bounded requests over the existing session link.
Each of at most eight active checkouts has a worker for files and Git. A lookup starts a
separate navigation worker on demand. A read during a commit can start a temporary worker
so other viewers can browse while hooks run. The host serializes every write across all
viewers of a checkout. During a commit, file views are read-only and temporary Git results
cannot authorize staging. Replies carry request IDs. Leaving the checkout cancels pending
requests. A Git write already in progress finishes on the original checkout while the host
is alive.

The [navigation worker](../runtime/src/code/language.rs) finds installed tools on the
session computer’s shell path. A lookup names the file version. Only unsaved edits require
sending the file text. The worker checks the version before opening a private buffer.
It closes the buffer at the end of the lookup or on cancellation. Each checkout retains
up to two servers for the current viewer. The tool and workspace identify a server.
The least recently used server gives way to a third. Each expires after two minutes of
inactivity. Switching viewers or leaving Code releases the servers. On Unix a private pipe
stops a server’s process group if its worker crashes.

An exact answer can finish before any search starts. Otherwise the worker can send a
single list of [possible matches](../runtime/src/code/language/matches.rs) using the
current buffer and one bounded Git search. This list carries the request ID and cannot
complete a request or navigate by itself. A server answer replaces the list, even when it
finds nothing. A viewer who reads without language servers asks for names only: that request
is answered by the list and starts no server. A location outside the checkout is reported
without its path or contents.
A cancelled request drains its final reply
before the next one uses the pipe. A late reply cannot replace another viewer’s result
or move the reader after a file change.

The [checkout watcher](../runtime/src/code/changes.rs) shares native filesystem notifications
across open Code panes. It watches the open file’s parent, expanded folders and Git metadata.
A burst produces a bounded set of invalidations. Only the selected file gets immediate priority.
The page batches folder and Git reads, and a matching version returns no file text. A completed
agent turn also refreshes the checkout, including changes in folders outside the watch set.
Focus and explicit Refresh recheck the view on filesystems that miss native events.

Only `kodosi ide` asks the viewer to navigate. Before accepting a reveal, the host rechecks
the terminal’s folder to account for a command run immediately after `cd`. The caller cannot
select a different checkout by supplying a path. The page tells the app which request the
person saw or sent away, and the next page of that session is not offered it again. External
writes update the open file in place.

The [editor](../libs/code/views/src/editor/autosave.ts) keeps unsaved text in memory.
It writes one version at a time. The worker rejects writes based on an outdated version.
The editor then loads the file from disk and clears undo history. If the connection fails
during a save, the editor checks the file before sending more text. The host does not replay
Git operations.

Closing Code and quitting the app share a final save attempt. The app allows two seconds
for it. A disconnection, a running commit or a failed write can leave unsaved text in
the editor. Closing the page discards that text.

Turning Code off closes its pages and removes the IDE manual from the device’s agent plugins.
The native app retries a failed renderer once. It restores keyboard focus only if the editor
had focus when it failed.

### Live documents

In [the document library](../libs/documents/), one host task orders edits to each file and
applies a batch at most once. Clients rebase edits that cross and resubmit them. The host
accepts outside changes together. If the host cannot safely merge or validate a change,
the file stays untouched and the pending work stays in the journal. If another program changed the
same place, the host asks everyone who can edit which version stays in the file, and puts the
other one beside it first. A page keeps the lines of a text file that were written in it, because
only their author hears that a program wrote over them.

Each format has a crate that reads, edits and writes it, and an editor page. Text and Office
packages are shared. A save changes only the edited places in the file that is on the disk. What
the editor does not understand stays there and goes along with what it belongs to. A table or a
name in a formula means cells, in the calculator of the host and in the page. What they cannot
work out keeps the result of the file. Formulas follow the new name of a column in the save, and
the open workbook takes them over from there.

A redaction in a PDF is the exception. It writes the file anew, and what can repeat the pages
goes: earlier versions, attached files, the description, the structure for screen readers and the
copies that other programs keep. The table of contents loses the words that no page shows any
more. A page that nobody can read counts as showing nothing, so a scan can lose all of its titles.

The editor loads a bundled page without network access. The page treats document text as data.
What it may load stands beside it in `content-security-policy.txt`. The apps and the browser host
send that rule with every file of the page, and without it they do not open the page.
Agents use the same host task through `kodosi doc`.

### Shared browser

[The browser host](../libs/browser/) runs one offscreen Chromium instance per profile
using prebuilt CEF. A signed feed supplies the engine for the local protocol version.
On macOS a local view composites the browser layer directly. On Linux and Windows it reads
two BGRA buffers from an anonymous mapping. Only local views receive process and mapping
identifiers. Remote views and local views without a usable layer share one video stream.

The host and the browser talk over two private connections that a one-time token opens. One of
them carries Chromium's DevTools, which run over a pipe inside the browser's process. There is no
debugging port, because every program on the computer could use it. Every command goes out once and
in order. The browser takes each at once, so one that leaves its commands waiting hangs, and the
host ends it.

The agent uses `agent-browser` to control its session's tabs. Private sessions share one
profile and the computer's ad-blocker settings. Each shared session gets a disposable
profile with isolated ad-blocker state.

### Marks

What people draw on a thing of the canvas is one sheet in the memory of the session's computer
([sheets.rs](../runtime/src/canvas/host/sheets.rs)), so everyone sees the same strokes on the same
picture, however wide their windows are. The device with the first stroke says what lies under it.
The sheet lasts until its last stroke is gone. It never goes to the disk, because it is a question
that waits, and no part of the file. Each device that has the marks open holds a pipe to the sheet.
A stroke has a number that nobody else uses, and the sheet knows which ones were taken off. So a
device that lost its connection says again what it heard nothing of, and nothing comes twice or
comes back.

When marks open by themselves is one rule for every app ([view.rs](../runtime/src/canvas/view.rs)).
The canvas names the things that have marks, and says whether somebody has them open now and when
drawing began there. So they open for a person who does not write there. For one who put them away
they stay closed at each new stroke, until drawing begins anew.

The page to draw on is one page for every app ([markup](../libs/notes/views/kit/src/markup)). It has
the pens of the notes, so it stands in their library. It shows pictures of the thing, because the
thing itself can change under a stroke and looks different in every window. The device that began a
sheet makes them all, because only its page has their width. It sends what its person sees, a short
page whole, and of a long one also the parts that others look at. The thing stays alive below, so a
browser goes on with its sound. An app takes the pictures and covers the thing with the page. The
scripts that move a page for its pictures, and put it back after them, are the same for every app
([canvas](../clients/assets/canvas)). The browser takes its picture itself, because an app on the
same computer shows the browser's layer and has no pixels of it.

A question brings the marked places along in at most four pictures
([picture.ts](../libs/notes/views/kit/src/ink/picture.ts)), because one picture of a long page would
be a strip that no agent can read. The runtime writes the words before them and picks where they go
([canvas.rs](../runtime/src/runtime/sessions/canvas.rs)). Once the agent has them, it takes exactly
those strokes off the sheet, and what somebody drew meanwhile stays.

### Screens

The [`kodosi-screen` helper](../libs/screen/) captures the screen and receives viewer input
from the host over pipes. It lives in `Contents/Helpers/` on macOS and beside `kodosi` on
Linux and Windows. The host checks [screen access](PRODUCT.md#canvas) for each viewer.

[One session](../libs/screen/crates/helper/src/session.rs) in the helper has the rules for every
desktop: who may type, when a capture runs, what is copied, and what the host knows. macOS,
Windows, Wayland and X11 answer the same few questions, such as where an input lands.
Input is played once or not at all. What still waits when someone loses control is dropped.

### Native app tools

The [session host](../runtime/src/desktop/) matches `kodosi desktop` to the running terminal
or Dosi process in a private session. `use` resolves a window by app, title or a reference
bound to the native window and process lifetime. An ambiguous name returns no target. Everybody
who looks at a session hears only that something changed about its window. What changed goes to
the owner alone: the runtime of each of their devices asks the session's computer and puts the
answer in the session's entry ([windows.rs](../runtime/src/runtime/sessions/windows.rs)).

The calling agent chooses the destination. `desktop spaces` lists online computers on the
same account. `windows` and `use` accept `--computer`; without it they use the active target's
computer or, before selection, the session host. There is no saved destination.
A [window route](../runtime/src/desktop/host/route.rs) binds the caller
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
The helper plays real input through the system, and on a Mac it sends keys straight to the app of the
window. It first asks the system which window is under the point, or has the keyboard. A press brings
a covered window to the front. If that fails, the control pauses and nothing is played.

### Takeover

The owner can start Takeover on the front app on a Mac or on an existing window. The first
path binds a process and window directly, without an agent run to start or resume. The second
isolates the owner's commands from the interrupted agent's references. Both use the same
native worker and Kodosi pointer as the CLI.

The [native host](../runtime/src/desktop/host/live.rs) interprets both typed instructions and
final speech. A partial transcript can warm a window read but cannot authorize input. An exact
match needs no model. The owner can resolve other phrases with Foundation Models on the Mac or,
by choice, [Copilot Decisions](../runtime/src/agents/host/decisions.rs) on the session host. The
matcher receives only the target phrase and eligible labels, never the text to type into a field.
The host binds the action to that observation, rechecks the control's identity and consumes its
reference once, within eight seconds.

### Video streams

The screen helper and browser engine use [the same encoders and flow control](../libs/stream/). A stream
uses HEVC while the computer can encode it and every viewer can decode it in hardware, and H.264 otherwise.
The viewer's runtime orders frames. The native app decodes and displays them.

One worker owns the screen of a computer and shows one display or one app window at a time. Each browser
window has its own. Viewers, the helper process and the app hand it steps, and it takes one after the other.
A viewer joins through a [pipe](../libs/stream/crates/stream/src/pipe.rs) that ends in a mailbox. There
newer news replace older ones, so a slow viewer gets less and holds up nobody.

One [flow](../libs/stream/crates/stream/src/flow.rs) per encoder follows which pictures each viewer
has. From the receipts it derives what the next picture may refer to, who needs a key frame and
every command to the encoder. The rate is what the network carries for the viewer in control, or
else for the slowest one. A datagram lane measures that. A viewer without one gets its pictures over
an ordered channel through the server: at first, where UDP is blocked, and always for a window of
another computer. For it the flow [reads the speed](../libs/stream/crates/stream/src/flow/speed.rs)
from the receipts. While pictures come later and later, the link is full and carries what came.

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
locked-down web view. On the device it sends changed text ranges and strokes against a known
revision, not the whole page, together with the bytes of the attachments that the change brings.
The notebook saves those first, then the page and the receipt of the edit in one write, and only
then answers. If it no longer has the revision, it returns the current page and says which edit it
has seen, so the editor can put its draft on top rather than applying a range to different text.

A person can ask Dosi or an agent from a note, and the notebook knows neither of them. The library passes a
question on, and [the runtime](../runtime/src/runtime/person/notes/asks.rs) owns it from there. It tells the
pages who can be asked, gives the words once to that agent in that run of its session, in the conversation
that its chat shows then, and waits for the answer to them, also over lost connections. A question gets a
turn of its own: the chat holds it until the agent rests, so no two questions share an answer or a drawing.
What people write in the chat still goes into the turn that runs, so the chat says where the answer ends and
which files the agent showed for it. The words of the note go below the question, after a line that also
tells the agent where its last message lands, and what the page has beside its words goes along in
pictures, as the marks on a canvas do. Dosi's log has no room for a long message, so the words of a long
note go to Dosi as a file with the name of the note, like its pictures. The runtime writes
the answer into the notebook as one edit, below everything on the note and with a drawing or a picture among
those files, so every device gets it and no page has to be open. An edit from a page that does not know of
the answer yet goes above it. Words that cannot go out within half a minute stay here until the person sends
them on or puts them away. The same agent gets them under the same name then, so they arrive once. When the
person stops a question or sends it to another agent, the words come back from the first one if it does not
have them yet, and a turn that is about nothing else stops. A turn in which somebody wrote words of their
own goes on. Its chat hears that also when its computer is away for a moment. Every open page hears how far
each question is, and whose answer came. The page in front draws only what is below the last line then, so
the caret stays where it is, and it waits until a pen rests. Undo takes that answer off the note again, and
nothing that was written since. When the note is gone or has no room, the answer stays in the chat, and the
pages say so. The questions lie beside the notebook of their account, with whom the person asked last, and
do not sync, because only this device waits for their answers. After a new start each one goes on where it
was: one whose words arrived waits for the answer, one for Dosi waits for its turn, and every other one
waits until the person sends it on. What became of a turn of Dosi counts once this device has read the log.

On a phone the runtime also decides which computer Dosi answers on: the one that the person picked,
else where Dosi answered last, else the first that can start something. The apps show it and pass a
pick on, and a question from a note goes to the same one.

The pencil module produces a path-only `.ink.svg` preview. When the person picks a drawing from
their own canvas, the runtime reads that revision and the editor copies its curves and fills into
the sketch, below the pen strokes. The notebook does the same with a drawing that comes with an
answer. Neither the source program nor SVG markup runs in the notebook. Ordinary images remain
attachments, and the computer whose canvas shows them makes the small copy for the note, because a
phone cannot; `file:<id>` in the ink map holds only their annotations. The `page:` layer holds the
paper and freehand marks without adding blocks to Markdown. A mark anchored to a paragraph stores
its vertical offset from that Markdown row. Text edits move the anchor, not the points, and each
view projects it onto its own layout. So only a view knows how far ink hangs below the last line,
and what the notebook writes there starts after `![](space:)`, a line that each view makes as tall
as that ink. How the person left the pens stays in the notebook's folder on the device and does not
sync.

The notebook packs stroke samples as binary deltas. A page keeps a short tail of new ink and
ordered ranges into immutable blocks. Each block is saved and synced before the page that names
it. A receiver keeps the last complete page visible while waiting for missing blocks. Erasing
changes the ranges, not the blocks; a block can be retired only when no saved revision,
pending merge or unanswered write still needs it.

The notebook belongs to the device, not to the sign-in. The runtime keeps one open whatever the sign-in does
and gives the apps a name for it, which each page sends back with what it writes, so a page never writes
into a notebook that opened after it. On one device each account has a notebook of its own, which syncs only
while that account is approved there. The notebook that no account owns merges into the first account that
syncs there; on a phone the notebook opens with that account.

## Projects

Devices encrypt and sign project messages, tasks, and repository links. The backend stores the
ciphertext, orders it, and tells members when something changed. A client hears the messages that are
new or changed, and all tasks and repositories. Older messages come as news for the one who asked for
them. A message waits up to half a minute for a server that is out of reach. It goes out under the id of
its request each time, so it arrives once. After that time it goes back into the box. Repository actions
run on the person's computer with their own Git or CLI credentials. See [Security](SECURITY.md) and the
[encryption design](CRYPTOGRAPHY.md).

Account deletion removes the author's messages from surviving projects, including projects
they left. Each affected project advances its content sequence once. The message page marks
the last such change so an offline client can discard cached history, load a fresh page and
reject stale replies. Task and repository pages can arrive at different times.

## Reports

The native form owns the draft and names the signed-in server. The app sends a target, a
retry ID and the text the person approved through the shared runtime. The backend derives the
reporter from the device and checks project membership before resolving a message author.
Operators review reports on their own server. See [Self-hosting](SELF-HOSTING.md#handling-reports).

## Localization

Each part localizes its own strings. The runtime gives clients English templates with named
parameters, which each device fills in its language. A desktop app tells its host that language,
because the host writes some words itself, such as those in the transcript of a meeting and in the
names of files. The `kodosi` command and logs stay in English. The backend's refusals stay in
English, and the runtime maps them to translated texts. Sign-in pages, the account page, and emails
live in [server/sign-in/](../server/sign-in/).

## Protocol contracts

The runtime, clients, and backend share the schemas in [protocol/](../protocol/) and the runtime's C
header; change them together. The backend advertises the versions that it supports, so an outdated
app asks to be updated and a newer one says that the server needs an upgrade.

A field of a command or of a message from another computer says its limits where it is declared, with [these
rules](../runtime/src/check.rs). What several fields owe each other, and a few limits that need
more than one line, stand in [validate.rs](../runtime/src/protocol/validate.rs). A rule for something that a
person types, such as a name, refuses in words for that person, and an app shows them as they are instead of
checking by itself.
