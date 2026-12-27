# Kodosi for iPhone and iPad

See [mobile access](../../docs/PRODUCT.md#mobile-access) for session controls, projects and
canvas gestures, and [DESIGN.md](DESIGN.md) for the visual system.

## Priorities and behavior

### Built for quick answers
The app is designed around agents waiting for input. Every session displays its status.
Tap a short answer to reply to a waiting agent. A notification opens the right session
even when the app has to start first. If a restart interrupted a task, one tap continues it.
A long press on a session or a project in a list marks
it unread or read. The session that you left last stays open for a minute, so it shows at once,
with what its program wrote meanwhile, when you come back to it. The first time you leave a
session, iOS asks whether Kodosi may notify you. You can enable notifications later in Settings.

### Terminal input and sizing
You can type directly into the terminal (with an accessory row for keys missing from the iOS
keyboard) or draft a longer reply in a composer that sends its text as a single paste. On an iPad,
drag files or pictures onto the terminal to send them to the session's computer. Kodosi types
their paths. Dragging text or a link pastes it directly. The phone resizes only the focused terminal.

### Screen and chat views
Sessions with chat-capable agents can toggle between the terminal screen (with the accessory key
row) and the chat view at any time. **Agents open in** in Settings applies your choice to all
your online computers. In chat, long-press a message, queued message or finished
reply to copy it in full, select part of it or hear it read aloud in its own language. Copy and
Read aloud also appear below the final reply.
Typing `@` lists your other running agents to
mention. A long press on one hands its work over instead. The attach key beside the mic adds
photos from the library or other files to your next message. On iPad you can also drag them
onto the chat. Pictures a tool showed the agent sit under the steps summary even when the steps are
closed. If the tool reported only a filename, you see the name instead. Tap a picture to fill the screen.
Pinch or double-tap to zoom. Swipe between pictures or swipe down to close.
Use Share to save or send a picture.

### Talking in chat
The chat mic dictates into one draft. While you speak, a checkmark keeps the words and a cross
discards just this dictation. Selecting the preview also returns to editing. A long pause, switching
chats or leaving the app stops listening and keeps the visible words with the original draft.
Only an explicit send delivers a message or answers a question. Use the mic again to start another
dictation. By default the device transcribes your speech locally. Replies appear as text. **Use Soniox for speech** in
Settings switches dictation, Read aloud and talking with Dosi to your own synced Soniox key.
A device without an available recognizer shows no mic key.

### Full-screen canvas
The canvas opens full screen only on request. When an agent shows
or updates something, the item shows for six seconds as a capsule under the canvas key, with its
name, so you can tap to open it. A dot then stays on the key until you look. After you close the
canvas or swipe the capsule away, an update stays quiet until the agent shows something again.

The canvas's switch says what the canvas holds: Files with their count, Browser, and Screen where
the computer can show one. Tapping Files with no files shows an empty page. Add a file opens
the picker. The plus after the file tabs adds a file. The key before them shows every file as a card.

**Mark up** at the top of the canvas draws over [what it shows](../../docs/PRODUCT.md#canvas) with a
finger or an Apple Pencil. The same key puts the marks away.

Browser tabs keep their place during recovery. On a narrow screen the browser shows the site name. Tap it to edit the full address.

### The bar of a narrow screen
A narrow bar shows icons without names. Sessions always has the first key. A setting chooses up to
three places after it, in your order (Notes, Dosi and Projects at first), and whether More or
Settings has the last key. The page of the last key lists the places with no key. A wide iPad screen
shows each place as a tab with its name and has no More.

### Notes
On a narrow screen, open Notes from the bar. If its key is hidden, open it as a sheet
from the last key on the bar. On a wide iPad screen it is one of the tabs. An
Apple Pencil draws anywhere on the page. Copying from the page or pressing Escape returns you
to Sessions to paste a prompt. If the device has a notebook, the sign-in pages show **Notes**.
Open it to use the notebook while signed out. The sheet stays open when sign-in returns.

### Remote Dosi
On iPhone, Back returns to the previous tab even when the keyboard covers the bar. If you
opened Dosi from More, Back returns there. The gear opens **Dosi settings** for the selected
computer. Settings has the same controls. **Find in chat** and **New chat** share the menu.

Dosi runs on your computers. Pick a computer above the composer. The picker appears only if you
have more than one computer or the chosen one is offline. You can attach photos or files to
the message. If the selected computer is offline while sending files,
the attachments stay in the composer for retry. Dosi's page
also follows the canvas of the selected computer's Dosi while it is in front:
a key at the top opens it over the page once it shows something, a capsule under that key names
what Dosi just showed. A step that showed something opens it there.

### Sharing from another app
Share text, links, photos or files to Kodosi. The share sheet saves a private copy on this
device. If notifications are already enabled, a quiet reminder opens Kodosi without naming
the content. Open and unlock Kodosi to see the share, edit the text and choose a session or
Dosi on one of your computers. Picking a destination opens it without sending anything.

In Chat or Dosi, **Send** submits a separate message without changing your draft or answering
a question. In Terminal, **Paste** inserts the file paths and text without pressing Return,
even when the session also has a chat. If the program cannot take line breaks as one paste,
edit the text or choose another destination. Sharing content grants no session access.

Close the sheet to decide later. **Pending shares** in Sessions keeps up to four shares for
seven days or until you sign out. A failed send stays there with its files. If Kodosi cannot
confirm delivery, check the destination before trying again. Reopening the app or reconnecting
does not resend the message.

### Talking with Dosi
In Dosi, the mic key beside Send starts a talk. English is the default language. Dosi answers aloud.
A talk bar takes the composer's place. It shows your words while you say them and the sentence that Dosi
says. Dosi's face shows whose turn it is. Dosi waits for you to finish your thought. Speak over Dosi to interrupt.
Dosi's page keeps the screen on during a talk. The talk
goes on behind another app and with the screen locked, so you can talk through a headset with the
phone in a pocket. Say "Talk with Dosi in Kodosi" to Siri, or add the **Talk with Dosi** control to
Control Center, the Lock Screen, or a supported iPhone's Action button. Both open Dosi's page.
The talk starts when the device and Kodosi are unlocked and Dosi's computer is connected.
While a talk goes on, the Lock Screen and the Dynamic Island show Dosi, the time that the talk
lasts, and a key that ends it. Short sounds tell you when
Dosi listens, when it took your words, and when the talk ends. "Stop" stops Dosi, "say that again"
makes it say its answer again, and "goodbye" ends the talk. The talk also ends with the stop key,
when you go to another page of Kodosi, when a call comes, when your headset goes away, or when
nobody speaks for some minutes. With local speech, no audio leaves the device. Soniox recognizes
language changes and speaks Dosi's replies in the language of the conversation.

### Waking a computer
Machines lists your computers. Open a computer's page there, from Settings or from its name in
the Sessions list. You can test wake, wake the computer, put it to sleep or choose when it stays
awake. The page shows what runs on the computer and which agents it has. You can install missing
agents, check for updates, and update them in place.

Sending a wake signal on iOS requires a special entitlement. Your iPhone or iPad asks one of
your awake computers on the sleeping computer's network to send it.

### In-person invites and QR device linking
Your friend invite can be shown as a QR code that a friend scans with the Camera app or inside
Kodosi. Kodosi asks before someone becomes a friend, so the scan sends the request only after they
confirm.

A new iPhone or iPad links in a single scan of a QR code shown on an approved computer. An
approved phone can scan a new device's code to approve it. Scanning with the system Camera app can
only enroll a new device; approving another device always starts inside Kodosi.

### App lock
When enabled, app lock requires Face ID, Touch ID, or the device passcode and conceals app content
in the app switcher while backgrounded. It covers Notes too while nobody is signed in. A device
without a passcode turns the lock off.
