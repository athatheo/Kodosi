# Kodosi for macOS

See [PRODUCT.md](../../docs/PRODUCT.md) for shared product decisions and [DESIGN.md](DESIGN.md) for
the visual system. The macOS app is the desktop reference client; the Linux and Windows app
matches its behavior.

## Window and navigation

The app lives in one window, and Notes has a second one. A sidebar lists your sessions grouped by computer and folder,
followed by shared sessions from friends, and then projects. Dragging a session up or down in its
folder, or among the pinned sessions, gives it another place, and the sidebar keeps that order on
this Mac. A right click on a session or a project in the sidebar marks it unread or read. The main
stage shows one session at a time or all open sessions as a grid, and the app remembers which. A
keyboard command palette (**Go to**) jumps to any session, project, person, or action. When an agent
or the `kodosi` command shows a session or a project while you work in another app, Kodosi shows it
in its window and bounces its Dock icon instead of taking the focus. Closing the window leaves
Kodosi in the menu bar with its sessions running; the first close while sessions run asks whether it
keeps running or quits.

**Notes** has a window of its own, so it stays open beside your sessions while you write, look
at your week or copy a prompt. It is there with no account too, and stays open when you sign in or
out. The sidebar's menu, **Go to**, the menu bar and a shortcut open it, and the same shortcut hides
it. Only you close it: a copied prompt and Escape leave it where it is.
On a prompt page, drag its copy key to paste the whole prompt without sending, or use the arrow
beside it to choose one of your running agents with a chat and send the prompt without changing its draft.
The pin at its top keeps it above your other windows. While you are in it, you are away from your
sessions: Kodosi's keys that open something, such as a new session, **Go to** or Settings, take you
back to the main window, its keys that act on a session do nothing, and a session or a project that
an agent shows waits in the main window, as it does while you work in another app.

**Machines**, in the sidebar's menu and behind a right click on one of your computers in the
sidebar, is the one place for a computer of yours: what it is, when it stays awake, if it wakes from
sleep, and the agents on it. From there you can install missing agents, check for CLI updates, and
update them in place without opening a terminal. A computer has one power key there for its state: Wake while it sleeps,
Sleep while it is awake. The page says little: a check when a wake was tried and worked, and words
only for the one thing that you must change. Settings lists your devices only to add and remove
them.

When devices have the same name, the Mac distinguishes this Mac from the others and adds a short
part of each other device’s ID to its name. Requests to sign in use a request reference instead.

## Starting and controlling sessions

The launcher represents the session about to open: choose the agent or terminal, host computer,
folder, an optional project (quiet icon until chosen), agent options, view (chat or terminal), and
an optional first prompt. Each agent remembers its last options for the next launch, and you can
edit those defaults in Settings. An agent whose terminal and chat keep separate conversations shows
one line that says so beneath the card. A shared project shows its members and a notice before
starting. **Resume a conversation** sits quietly beneath the card to open saved conversations.
Quick Terminal, Same Agent, and a folder's `+` button bypass the launcher to open a session
immediately.

Each session's header lets you share or rename the session and open or close its canvas.
A session on its own branch shows how many lines the branch changed, and
clicking the count shows the diff on the canvas. When a restart stopped its agent in the middle of a
task, the header offers to continue it.

A session supports both a terminal screen view and a chat view. The header switches between them
without stopping the terminal. The model key in the chat composer shows the running agent's settings.
The answer that ends a turn has a key under it that copies it whole, as written, and pointing at a message of yours shows that key
beside it. Typing `@` lists your other running agents to mention, and dropping a session from the sidebar or its
header onto a chat asks whether to mention its agent or hand its work over. Pasting pictures or
other files into the message field, or dropping them on the chat, adds them to your next message.

Pictures show in the chat where they came: in the message that they came with, small in a step of
the agent once you open the step, and on their own under the agent's words when the agent made them
to show. A click opens a picture large over the window, where the arrow keys go through all of the
chat's pictures, a pinch, a double click or a scroll with Command zooms, and Copy and Save keep it.

In the chat view, the mic key beside Send lets you talk instead of typing. Your words appear as your
next message while you speak, after any words you typed, and the message sends after a long pause,
so you can stop to think; Send sends it without waiting for the pause. While the agent asks a
question, only Send answers it with your words. While you talk, the mic key turns into a stop key:
stop, or click the words to change them, and words that did not go out stay in the composer. One
chat listens at a time, so talking in another chat ends the first. Speech turns into text on this
Mac, so no audio leaves it, and replies stay text. A Mac that can't turn speech into text in any of
your languages shows no mic key.

## Canvas, projects, and Dosi

The canvas opens beside its session and can expand to take over the main stage while keeping the
session live in a small corner tile.

On a session of another of your Macs, the canvas can show that Mac's screen: pick a display or a
window, pinch to zoom, and point, click, and type there. The Mac's pointer shape becomes your own
while it is over the screen. App shortcuts stay with Kodosi, as in a terminal. Text copied there is
on your clipboard too, and pasting there brings your clipboard along.

Each project puts its chat alongside its work: sessions, tasks, and linked repositories.

Dosi lives at the bottom of the sidebar, which widens to hold the conversation, with a Back key that
returns to your sessions and projects. Dosi's canvas takes the place of the stage beside the
conversation: a key at the top of the conversation shows and hides it, a step that showed something
opens it there, and it opens by itself only while you write to Dosi. If Dosi asks a question about a
specific session, that prompt also appears directly on the session. Settings let you edit Dosi's
instructions (`SOUL.md`) and memory (`MEMORY.md`, up to 200 lines and 12 KB), synced across your
computers.

Pick, paste or drop pictures and files in Dosi’s composer to send them with a message or on their own.
The mic beside **Ask Dosi**, in the sidebar and in the conversation, dictates into your message.
Your words appear after any you typed. Stop keeps them to edit, Cancel discards only the dictation,
and only Send or Return sends the message. Dosi does not answer aloud on the Mac.

The separate **Record meeting** key beside the mic lets Dosi listen to a call or a meeting: you pick the
app that plays the call, with the apps that play sound now first, all the sound of this Mac, or the
people in this room, whom only the microphone hears; choose whether Dosi writes notes at the end;
and confirm that everyone who speaks knows. Opening the popover starts the download of the speech
models of the chosen language in the background, unless the Mac is on a hotspot or in Low Data Mode;
the download goes on when the popover closes, and the start waits for it or makes it. While Dosi listens, a bar above the message box shows
the time, how loud you and the call are, or the room, and a Stop key, and Dosi's row in the sidebar
has a red dot.
When the call starts, the transcript opens on this Mac's Dosi canvas, and a page on the canvas that
is at its end stays there while its file grows. Dosi stops listening when the Mac goes to sleep,
when Dosi turns off, or when Kodosi quits, which first gives the last words to the transcript.
Kodosi asks for the microphone before it starts the call, and it frees the models when the call
ends. When the call gives no sound for a while, the bar says where System
Settings allows Kodosi to hear it, with a key that opens it there.

## Shortcuts, permissions, and trust

App shortcuts match Ghostty's defaults for shared actions and are customizable in Settings. All
other keystrokes go directly to the program running in the terminal. Text dropped on a terminal is
pasted there and never presses Return: text with line breaks goes in only when the program takes
it as one paste (bracketed paste), and is refused otherwise.

Programs running inside Kodosi inherit the macOS permissions granted to Kodosi, just like any
other terminal app. Settings shows the grants macOS reports to Kodosi. Check Full Disk Access,
App Management and Local Network in System Settings. The guide there leaves keyboard focus with
macOS, including when it asks for a password.
While an agent works or waits, the sidebar offers notifications. Only a click there or in
Settings asks macOS for permission, never a background alert.
Listening to a call asks for the microphone and for the sound of other apps (System Audio
Recording), a meeting in the room only for the microphone, and neither asks for the screen, so
programs in terminals inherit those two as well.
Sharing this Mac's screen with your other devices is off until you turn it on in Settings or on
the canvas. Turning it on asks for at most one missing permission, recording before control.
Settings and this Mac's canvas show what still needs permission without asking again.

The app can preview an agent's saved provider conversations read-only without modifying them, and
resume any conversation in a new session via the provider's CLI.

Kodosi asks before someone becomes a friend, since friends get full interactive control over any
session you share with them, and before any other change lets someone new into your sessions or
projects. The question appears as a sheet on Kodosi's front window, or on its own while no window
is open. While you work in another app, Kodosi bounces its Dock icon and waits instead of taking
the focus.
