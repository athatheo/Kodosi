# Kodosi for iPhone and iPad

See [mobile access](../../docs/PRODUCT.md#mobile-access) for session controls, projects and
canvas gestures, and [DESIGN.md](DESIGN.md) for the visual system.

## Priorities and behavior

### Built for quick answers
The app is designed around agents waiting for input. Every session displays its status, common
short answers for waiting agents are one tap away, and tapping a push notification jumps straight
into the session that needs you, even from a cold launch. An agent that a restart stopped in the
middle of a task goes on with one tap too. A long press on a session or a project in a list marks
it unread or read. The session that you left last stays open for a minute, so it shows at once,
with what its program wrote meanwhile, when you come back to it. The first time you leave a
session, iOS asks whether Kodosi may notify you, and Settings turns notifications on later.

### Terminal input and sizing
You can type directly into the terminal (with an accessory row for keys missing from the iOS
keyboard) or draft a longer reply in a composer that sends its text as a single paste. On an iPad,
files and pictures dropped on the terminal go to the session's computer, which types their paths,
and dropped words or a link go in as a paste. The phone only resizes a terminal while that terminal
has focus.

### Screen and chat views
Sessions with chat-capable agents can toggle between the terminal screen (with the accessory key
row) and the chat view at any time. **Agents open in** in Settings applies your choice to all
your online computers. In the chat, a long press on a message, a finished
answer, or a message that waits for the agent copies it whole, as written, opens it to select part
of it, or reads it aloud in the voice of its language. The answer that ends a turn also has the keys
that copy it and read it aloud right under it. Typing `@` lists your other running agents to
mention, and a long press on one hands its work over instead. The attach key beside the mic adds
photos from the library or other files to your next message; on an iPad you can also drop them on
the chat. Pictures a tool showed the agent sit under the steps summary even when the steps are
closed. If the tool reported only a filename, you see the name instead. A tap opens a picture
over the whole screen: pinch or double-tap to zoom, swipe to the chat's other pictures, swipe down
to close it, and Share saves or sends it.

### Talking in chat
The chat mic dictates into one draft. While you speak, a checkmark keeps the words and a cross
discards just this dictation. Selecting the preview also returns to editing. A long pause, switching
chats or leaving the app stops listening and keeps the visible words with the original draft.
Only an explicit send delivers a message or answers a question. Use the mic again to start another
dictation. Speech
turns into text on the device by default, and replies stay text. **Use Soniox for speech** in
Settings switches dictation, Read aloud and talking with Dosi to your own synced Soniox key.
A device without an available recognizer shows no mic key.

### Full-screen canvas
The canvas opens full screen on demand and never interrupts you automatically. When an agent shows
or updates something, the item shows for six seconds as a capsule under the canvas key, with its
name, so you can tap to open it. A dot then stays on the key until you look. After you close the
canvas or swipe the capsule away, an update stays quiet until the agent shows something again.

The canvas's switch says what the canvas holds: Files with their count, Browser, and Screen where
the computer can show one. Tapping Files with no files shows an empty page. Add a file opens
the picker. The plus after the file tabs adds a file, and the key before them shows every file as a card.

**Mark up** at the top of the canvas draws over [what it shows](../../docs/PRODUCT.md#canvas) with a
finger or an Apple Pencil. The same key puts the marks away.

Browser tabs keep their place during recovery. On a narrow screen the browser shows the site name. Tap it to edit the full address.

### The bar of a narrow screen
A narrow bar shows icons without names. Sessions always has the first key. A setting chooses up to
three places after it, in your order (Notes, Dosi and Projects at first), and whether More or
Settings has the last key. The page of the last key lists the places with no key. A wide iPad screen
shows each place as a tab with its name and has no More.

### Notes
On a narrow screen, Notes is a place of the bar when it has a key there, and else a sheet that
opens from the page of the bar's last key. On a wide iPad screen it is one of the tabs, and an
Apple Pencil draws anywhere on the page. A copy from the page, or Escape, lowers it, and the
place then gives way to Sessions, where a copied prompt is going. While nobody is signed in, a
device that kept a notebook has a **Notes** key on the sign-in pages, which opens the notebook as
a sheet that stays up when the sign-in comes back.

### Remote Dosi
On iPhone, Back returns to the previous tab even when the keyboard covers the bar. If you
opened Dosi from More, Back returns there. The gear opens **Dosi settings** for the selected
computer. Settings has the same controls. **Find in chat** and **New chat** share the menu.

Dosi runs on your computers. You pick which of your computers to message, in a key above the
composer that shows only when you have more than one computer or the chosen one is offline, and can
attach photos or files to the message. If the selected computer is offline while sending files,
the attachments stay in the composer for retry. Dosi's page
also follows the canvas of the selected computer's Dosi while it is in front:
a key at the top opens it over the page once it shows something, a capsule under that key names
what Dosi just showed, and a step that showed something opens it there.

### Sharing from another app
Share text, links, photos or files to Kodosi. The share sheet saves a private copy on this
device. If notifications are already enabled, a quiet reminder opens Kodosi without naming
the content. Open and unlock Kodosi to see the share, edit the text and choose a session or
Dosi on one of your computers. Picking a destination opens it; it does not send anything.

In Chat or Dosi, **Send** submits a separate message without changing your draft or answering
a question. In Terminal, **Paste** inserts the file paths and text without pressing Return,
even when the session also has a chat. If the program cannot take line breaks as one paste,
edit the text or choose another destination. Sharing content never grants session access.

Close the sheet to decide later. **Pending shares** in Sessions keeps up to four shares for
seven days or until you sign out. A failed send stays there with its files. If Kodosi cannot
confirm delivery, check the destination before trying again. Opening the app or reconnecting
never repeats a send.

### Talking with Dosi
In Dosi, the mic key beside Send starts a talk: you speak in English by default, and Dosi answers aloud. A talk
bar takes the composer's place. It shows your words while you say them and the sentence that Dosi
says, and Dosi's face shows whose turn it is. Dosi answers when you finished your thought, and words
that you say over its voice stop it. Dosi's page keeps the screen on during a talk, and the talk
goes on behind another app and with the screen locked, so you can talk through a headset with the
phone in a pocket. Say "Talk with Dosi in Kodosi" to Siri, or add the **Talk with Dosi** control to
Control Center, the Lock Screen, or a supported iPhone's Action button. Both open Dosi's page;
the talk starts after the device and Kodosi are unlocked and Dosi's computer is connected.
While a talk goes on, the Lock Screen and the Dynamic Island show Dosi, the time that the talk
lasts, and a key that ends it. Short sounds tell you when
Dosi listens, when it took your words, and when the talk ends. "Stop" stops Dosi, "say that again"
makes it say its answer again, and "goodbye" ends the talk. The talk also ends with the stop key,
when you go to another page of Kodosi, when a call comes, when your headset goes away, or when
nobody speaks for some minutes. With local speech, no audio leaves the device. Soniox recognizes
language changes and speaks Dosi's replies in the language of the conversation.

### Waking a computer
Machines lists your computers. Each has a page, which also opens from Settings and from its name
in the Sessions list, to wake it, check its wake, put it to sleep and choose when it stays awake. The page also shows what the
computer runs and the agents on it, where you can install missing agents, check for updates, and update them in place. iOS lets only apps with a special entitlement send the wake
signal, so an iPhone or iPad never sends it. It asks one of your awake computers on the network of
the sleeping computer.

### In-person invites and QR device linking
Your friend invite can be shown as a QR code that a friend scans with the Camera app or inside
Kodosi. Kodosi asks before someone becomes a friend, so the scan sends the request only after they
confirm.

A new iPhone or iPad links in a single scan of a QR code shown on an approved computer, and an
approved phone can scan a new device's code to approve it. Scanning with the system Camera app can
only enroll a new device; approving another device always starts inside Kodosi.

### App lock
When enabled, app lock requires Face ID, Touch ID, or the device passcode and conceals app content
in the app switcher while backgrounded. It covers Notes too while nobody is signed in. A device
without a passcode turns the lock off.
