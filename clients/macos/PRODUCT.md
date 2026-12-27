# Kodosi for macOS

See [PRODUCT.md](../../docs/PRODUCT.md) for shared product decisions and [DESIGN.md](DESIGN.md) for
the visual system. The macOS app is the desktop reference client; the Linux and Windows app
matches its behavior.

## Window and navigation

The sidebar lists projects above sessions. It groups your sessions by computer and folder.
Sessions that friends share with you follow your own.
Drag sessions within a folder or within **Pinned** to set their order on this Mac. Right-click
a session or project to mark it read or unread.

In **Settings > General**, turn on **Group unread sessions below Projects** to collect unread
sessions in **Unreads**. A session stays there while you read it. When you select another session,
the one you read returns to its folder or its place in **Pinned**. The section hides when empty.

The main stage remembers your choice of a single session or a grid of open sessions. A
keyboard command palette (**Go to**) jumps to any session, project, person, or action. When an agent
or the `kodosi` command shows a session or a project while you work in another app, Kodosi shows it
in its window and bounces its Dock icon instead of taking the focus. Closing the window leaves
Kodosi in the menu bar with its sessions running; the first close while sessions run asks whether it
keeps running or quits.

**Notes** has a window of its own, so it stays open beside your sessions while you write, look
at your week or copy a prompt. It is there with no account too, and stays open when you sign in or
out. **Open Notes** in the Dock menu or the **Window** menu opens it or brings it forward,
including when minimized. The sidebar's menu, **Go to** and the menu bar also open it.
The Notes shortcut brings it forward or closes it if it already has the keyboard. A copied
prompt and Escape leave it where it is.
On a prompt page, drag its copy key to paste the whole prompt without sending.
The pin at its top keeps it above your other windows. While you are in it, you are away from your
sessions: ⌘N makes a note, Kodosi's keys that open something, such as **Go to** or Settings, take
you back to the main window, its keys that act on a session do nothing, and a session or a project
that an agent shows waits in the main window, as it does while you work in another app.

Hover over one of your computers in the sidebar to open its settings or, if it is asleep and can
be woken, wake it. **Machines** also opens from the sidebar menu or a right click on the computer.
It shows when the computer stays awake, whether it wakes from sleep, and the agents on it.
From there you can install missing agents, check for CLI updates, and
update them in place without opening a terminal. A computer has one power key there for its state: Wake while it sleeps,
Sleep while it is awake. The page says little: a check when a wake was tried and worked, and words
only for the one thing that you must change. Settings lists your devices only to add and remove
them.

When devices have the same name, each of them has the end of its ID behind its name, also a device
that asks for approval, so the question names the row that the list shows.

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

Pictures appear with their message or on their own under the agent's words when the agent made them
to show. Pictures a tool showed the agent sit under the steps summary even when the steps are
closed. If the tool reported only a filename, you see the name instead. A click opens a picture
large over the window, where the arrow keys go through all of the chat's pictures, a pinch, a
double click or a scroll with Command zooms, and Copy and Save keep it.

The chat mic dictates into one draft. While you speak, a checkmark keeps the words and a cross
discards just this dictation. Selecting the preview also returns to editing. A long pause, switching
chats or leaving the app stops listening and keeps the visible words with the original draft.
Only an explicit send delivers a message or answers a question. Use the mic again to start another
dictation. One chat listens at a time. By default speech turns into text
on this Mac and replies stay text. **Use Soniox for speech** in Settings > General enables cloud
dictation, Read aloud and meeting transcription using your own synced key. The mic appears when
the selected recognizer is available.

## Canvas, projects, and Dosi

The canvas opens beside its session and can expand to take over the main stage while keeping the
session live in a small corner tile.

**Settings › General › Code** adds an optional [Code section](../../docs/PRODUCT.md#code)
to session canvases. Use the sidebar key to make room for a file. Command-click a symbol
to jump to its definition or hold Option as well to find its implementation. Type directly in the file.
Code saves to the session computer half a second after your last edit. Command-S requests
an immediate save. Keep Code open while a save is pending. External edits replace unsaved text.

**Mark up** in the canvas's header draws over [what the canvas shows](../../docs/PRODUCT.md#canvas).
When you open it, the keyboard is in the box for a few words, so you can draw and type at once.
Escape or the same key puts the marks away, and your session or Dosi has the keyboard again. While
the canvas has the main stage, the small session steps behind the marks, because it would cover
their keys.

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
and Send or Return sends the message after dictation ends. Dosi does not answer aloud on the Mac.

**Record meeting** sits in the message bar of a local agent's chat, beside the plus, and beside Dosi's
mic. A session shown as a terminal has no key for it: **Session › Record Meeting…** in the menu bar
starts one there.
One meeting can run at a time. The picker lists apps playing audio first, then offers all Mac
audio or the room. With Soniox, confirm everyone agrees to send the audio, or choose local speech
for this meeting. Only local speech downloads language models, unless the Mac is on a hotspot or in
Low Data Mode. Closing the picker leaves the download running. The recording bar names the
session and source, shows elapsed time and audio levels, and keeps **Stop** within reach when
you switch sessions. Dosi's bar sits above its composer while the panel is open. The menu bar
also offers Stop. Sleep and quitting end the recording.

## Shortcuts, permissions, and trust

App shortcuts match Ghostty's defaults for shared actions and are customizable in Settings. The
menu bar lists every command, and **Settings › Shortcuts** lists each with its keys. A key the
person gives to a command stays that command's when a later version makes it another's default. All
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
