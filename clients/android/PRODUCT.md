# Kodosi for Android

See [mobile access](../../docs/PRODUCT.md#mobile-access) for session controls, projects and
canvas gestures, and [DESIGN.md](DESIGN.md) for the visual system.
Android 15 or newer is required.

## Sign-in and device linking

Sign-in opens in a browser Auth Tab (falling back to a Custom Tab if unsupported) and returns to
the app automatically. A new phone or tablet can be approved by scanning a computer's QR code,
entering or scanning a verification code on an existing approved device, entering a recovery key,
or starting fresh. Scanning with the system camera can only start enrolling a new device; approving
another device always starts inside Kodosi. While you are on the way in, three steps (you, Kodosi,
this device) show how far it is. Connection failures explain the cause and offer Retry.

## Sessions

The **Sessions** tab groups sessions by computer and folder (your own computers first, then each
friend's), displaying each agent's icon and status indicator. A small square at the icon marks a
session that others can use, in the colour of its project, and the pictures of the people who are
in it now stand at the end of its card. A folded folder says how many sessions it holds. The tab
badge counts waiting sessions you can answer. Tapping the name of one of your computers opens its page. A long press on
a session, or on a project in the Projects tab, marks it unread or read.

Tapping `+` launches a shell or agent on any of your online computers running Kodosi, letting you
pick account, model, effort, context window, fast mode, whether it opens in its terminal or its
chat, permissions, verbosity, folder, and initial prompt. You can also launch directly inside a
project, and the new session opens once it starts.

Inside a terminal, the phone only sets terminal dimensions while focused, clamping to at least 10
rows. When screen space is tighter, the viewport follows the bottom rows (or tracks down to the
cursor when it sits higher up).

A session that you open again soon after leaving it, or that comes back from the background, shows
its last screen at once and says Reconnecting until it is live again. Until then the screen only
shows: keys, text, pastes and quick answers do not go to the session, because the session can ask
something else by now. The phone lets go of a kept screen when its session closes or starts again,
or when its owner or the account changes.

A short loss of the connection does not stop your typing: what you type goes in when it is back,
once and in order. When it stays away for more than ten seconds, the phone keeps only the part of
the line it knows it never sent. You can finish typing, then **Review** that text against the live
prompt, edit it and paste it without pressing Return, or discard it. It stays hidden until you ask
to see it: a terminal can be asking for a password. Leaving the terminal clears the text. The phone
never replays keys, guesses what reached the other end, or sends the rest of an interrupted command
on its own.

You can type directly into the terminal (with an accessory row for extra keys) or use the composer
to send a paste plus Return on tap. Back hides the keyboard, then closes the composer. Its text
stays until you send it. While an agent is waiting, quick-answer buttons
`1`, `2`, and `3` respond without bringing up the soft keyboard, and an agent that a restart stopped
in the middle of a task goes on with one tap. Hardware keyboards type directly into the terminal,
and landscape mode hides the header while typing.

Sessions with chat-capable agents support toggling between the terminal screen and chat view in the
header. Dragging scrolls the terminal, or the program in it when that one fills the screen or takes
the mouse. Text selection, copy/paste, shared link rules, header renaming, live agent setting
changes (with a notice when queued for the next turn), and Android's predictive back gesture are all
supported. Pictures and other files pasted or dropped onto the terminal go to the session's
computer, which types their paths. In the chat view, a long press on a message, also one that still
waits for the agent, or on a finished agent answer offers to copy it as written, to select part of
it, or to read it aloud in the voice of its language. The answer that ends a turn also has the keys
that copy it and read it aloud right under it. A long press also quotes the words in a reply or
uses them as a new draft when the composer is empty. Find in chat, in the session menu, moves
between matches in the loaded conversation. Typing `@` lists your other running agents to
mention, and a long press on one hands its work over instead. The attach key in the composer adds
pictures from the system photo picker or any files from the system file picker, and pictures and
files pasted or dropped into the field join the message too; they wait above your words until Send
takes them, with or without words. Your pictures stay with your messages. Pictures the agent draws
stand on their own. Pictures a tool showed the agent sit under the steps summary even when the
steps are closed. If the tool reported only a filename, you see the name instead. A tap opens a
picture large over the chat: pinching or a double tap zooms, a swipe goes to the chat's other
pictures, Share sends or saves it, and Back, the close key, or a swipe down closes it.

The chat mic dictates into one draft. While you speak, a checkmark keeps the words and a cross
discards just this dictation. Selecting the preview also returns to editing. A long pause, switching
chats or leaving the app stops listening and keeps the visible words with the original draft.
Only an explicit send delivers a message or answers a question. Use the mic again to start another
dictation. Speech
turns into text on the device by default, and replies stay text. **Use Soniox for speech** in
Settings switches dictation, Read aloud and talking with Dosi to your own synced Soniox key.
A device without an available recognizer shows no mic key.

From a session's menu, its owner shares it with friends or with a project, and everyone else sees
who shared it with them. A change that lets someone new in waits for the owner's OK in a dialog,
one question at a time; when the owner says no, the change ends without a message.

## Canvas

The canvas opens full screen only when requested. Items already there when the phone first sees the session's canvas
stay quiet; a new or updated item shows for six seconds as a capsule under the canvas key, with its
name, and opens on tap, without interrupting your view. A dot then stays on the key until you look.
After you leave the canvas or swipe the capsule away, file edits stay quiet until the agent shows
something again. While open, the canvas follows explicit agent `show` events rather than background
file edits.

The canvas switch shows Files with their count, Browser, and Screen where the computer can show
one. Choosing Files opens the Files page even when it is empty. Choose **Add a file** there or use
the plus after the file tabs to open the picker. The key before the tabs shows every file as a card.

Files open as tabs or cards, with support for adding files via the system file picker, saving a
copy, removing items, or asking the agent about selected content. Tabs run from the last file
shown to the first, and removing the shown file shows the tab that takes its place. Documents, spreadsheets,
presentations, PDFs, and text files edit live, images and pages (an SVG is one) support zoom, and the
shared browser provides tabs, history, named remote cursors, keyboard input, and downloads. The address
bar shows the site name and expands to edit the full address. On a phone, **More** holds Back,
Forward and Reload when they don't fit beside it.

**Mark up** at the top of the canvas draws over [what it shows](../../docs/PRODUCT.md#canvas) with a
finger or a pen. The same key or Back puts the marks away. **More** has Mark up too, and on a small
phone only **More** has it.

When viewing a computer's screen, the phone keeps each session's zoom level and continues
playing through rotation. It follows another device's choice of display or window until you
take control.

The screen and shared browser keep the last picture dimmed during a connection loss and show
“Reconnecting” only after a delay. Touches wait for a fresh picture, and what you type into a page
still arrives. Opening a sleeping browser wakes it. A single line explains
when the computer is locked, asleep, offline, using another account, missing permissions or
no longer sharing. Only an unexpected failure gets a **Try again** action.

## Projects, friends, and Dosi

Projects combine chat, tasks, linked repositories, members, and sessions. You can start a session
in a project or add one of your own from any computer. Wide screens show the chat alongside tasks,
repositories, or sessions. You can create tasks and link repositories on the phone.
For a task linked to an issue, **Open issue** takes you to its repository.
Kodosi on a computer can import, create and change issues using the credentials on that computer.

**Friends** (opened from Settings, with a badge for pending requests) manages friend requests,
verified friends, trust verification, and blocked users. It generates QR codes for your invite and
scans friends' QR codes completely on-device without Google Play services. Sending or accepting a
request, verifying a friend, and trusting a changed identity each ask for your OK first. You can
block or report users from their profile, request, project member list, or chat message.

**Dosi** provides your synced conversation, choice prompts, and target-computer picker (any online
computer, or the one that answered last, which is the default). The picker shows above the composer
only when you have more than one computer or the chosen one is not connected. Messages for an
offline computer queue until it returns, and you can stop a turn from the composer, cancel a queued
message, or start a new chat.

The back arrow stays in reach when the keyboard covers the bar and returns to the previous
page. The gear opens **Dosi settings** for the selected computer. Settings has the same
controls. **Find in chat** and **New chat** share the menu.

Pictures and files use the same picker, previews, and remove keys as session chat. A message with
attachments waits in the composer until its computer is online. Share text, links, photos or
files to Kodosi from another Android app, edit the message and review or remove attachments.
Kodosi takes private copies while the sending app still grants access. A share shortcut suggests a
destination. Choose a session or Dosi on a computer to open it, then **Send** a separate chat
message or **Paste** the paths and text into the terminal without Return. The live view determines
the action. A failed share stays in the sheet for retry until you dismiss it; it never replaces
your draft or answers a provider question.
While Dosi's screen is in front, it follows the canvas of that computer's Dosi: a key in its header
opens the canvas once it shows something, and a capsule under that key names what Dosi just showed. A file in
the conversation opens only on the Dosi canvas that showed it. Find in chat, in Dosi's menu, finds words in
the loaded conversation, and a long press on a message offers the same draft actions as session chat.
Typing `@` in Dosi lists visible running agents; tapping one inserts its session name without sending.

The mic key beside Send in Dosi starts a talk: you speak in English by default, and Dosi answers aloud. A talk
bar takes the composer's place and shows your words while you say them and the sentence that Dosi
says. Dosi answers when you finished your thought, and words that you say over its voice stop it.
Dosi's page keeps the screen on during a talk, and the talk goes on when you turn the screen off or
go to another app, so you can talk through a headset with the phone in a pocket. If Android can't
switch to the selected headset, the talk stops before Dosi speaks. A talk also starts
without the app open: from the shortcut of Kodosi's icon on the home screen, and from a tile in the
quick settings, which also ends a talk that goes on. Both open Dosi's page, after the app's lock,
and the talk starts when Dosi's computer is connected. Without an available recognizer the device
shows no shortcut, and its tile is off. While a talk goes on, Android shows it as a call with
Dosi, also on the lock screen and as a Live Update where the phone has them: Dosi's turn, the time
that the talk lasts, and a key that ends it. Short sounds tell you when Dosi listens, when it took
your words, and when the talk ends. "Stop" stops Dosi, "say that again" makes it say its answer
again, and "goodbye" ends the talk. A talk that goes on stays when the app locks. The talk also ends
with the stop key, when you go to another page of Kodosi or swipe Kodosi off the recent apps, when
another app takes the sound, as for a call, when your headset goes away, or when nobody speaks for
some minutes. With local speech, no audio leaves the device. Soniox recognizes language changes
and speaks Dosi's replies in the language of the conversation.

## The bar of a phone

The bar of a phone shows icons without names. **Sessions** always has the first key. A setting
chooses up to three places after it, in your order (Notes, Dosi and Projects at first), and
whether **More** or **Settings** has the last key. The page of the last key lists the places with no
key, and Back returns to it from each. While a page scrolls down, the bar shrinks to one round key
at the left with the icon of the place in view; it opens again when the page scrolls up, at the
end of the page, or at a touch. A tablet or another wide window shows each place with its name in
its rail and has no More.

## Notes

On a phone, **Notes** is a place of the bar when it has a key there, and else a page from the
list of the bar's last key that fills the screen until Back lowers it. On a tablet or another wide
window it is a place of the rail. While nobody is signed in, a device that kept a notebook has a
**Notes** key on the sign-in pages, which opens the notebook over them until Back lowers it.
On those pages a note cannot go to an agent. **Open chat** in the K bar leaves Notes for that chat.
On an e-paper tablet with a pen, a note opens ready to write, up to the edges of the paper. A finger
scrolls the page without bringing up the keyboard. Tap **Keyboard** to type, and again to return to
the pen. A tap on the title renames the note.
Crossing strokes and holding the nib still leave the handwriting alone. Use Eraser, Shapes, Undo
and Redo instead of gestures. Switching notes and back returns to the same line.
On supported BOOX readers, the panel itself draws Pen, Fineliner, Marker and Eraser, pausing cleanly
while a tool or a menu changes so the screen never freezes. The strokes stay editable. If the pen
reader cannot start, Android takes over.

## E-paper displays

On an e-paper display, the app keeps still and draws in paper and ink, as its
[design](DESIGN.md) describes. It recognizes BOOX and Bigme devices, and a setting turns the
e-paper look on or off for any device. A terminal shows what the person types at once and a
program's output a few times a second, waits for a program's synchronized update to finish, and
shows an animated picture's frame of the moment. Answers that stream into the chat appear in steps.
The shared browser and a computer's screen show a few pictures a second while you work in them and
fewer while you watch, always ending on the newest, and other people's pointers move in steps. Notes drops its shadows and fades, and its caret stops blinking.
A session's menu offers Refresh screen, which clears the ghosts that quick updates leave: on a BOOX
through its own full refresh, elsewhere with a black and then a white screen. On a BOOX, Settings
explains which battery settings let notifications arrive.

## Settings, notifications, and security

**Machines** lists your computers. Each opens a page to wake it, check its wake, put it to sleep
and choose when it stays awake, with the agents on it. The page also opens from Settings.

In Settings, **App text size** can enlarge Android's text size by 20% or 40%, including in Notes
and the navigation rail. **Terminal text size** changes just the terminal.

**Settings** also covers linked devices, recovery key management, theme, the e-paper look,
the keys of a phone's bar, whether session lists lead with the agent summary before the
session name, whether agents open in their terminal or their chat, keep-screen-on, document
viewers, notifications, app lock, language, open-source licenses, legal/support links, sign-out,
and account deletion. **Agents open in** applies your choice to all your computers that are on.

Push notifications fire when none of your devices are active. Session and computer names come
from a local bounded cache (falling back to generic labels when uncached). Waiting alerts use a
high-priority channel while done/failed alerts use a quiet channel, grouped per computer. Tapping
a notification opens that session after sign-in and app lock, and viewing a session on any
device clears its notification automatically.

App lock prompts for biometrics or device credentials on launch and after one minute away, hides
app content in the recent-apps switcher, and protects background content during screen sharing.
Device keys and auth credentials use authenticated encryption backed by Android Keystore, and app
data is excluded from Android backups and device transfers.

The app respects either the system language or its own per-app language setting, uses bottom
navigation on phones and a navigation rail on wide screens, and honors Android accessibility text
and touch-target settings (while terminal font size keeps its own control).
