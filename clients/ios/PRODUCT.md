# Kodosi for iPhone and iPad

See [PRODUCT.md](../../docs/PRODUCT.md) for shared product decisions and [DESIGN.md](DESIGN.md) for
the visual system.

The iOS app lets you watch, answer, and control sessions running on your computers or shared by
friends, launch new sessions on your computers, and participate in projects. It never hosts
sessions locally. Starting an agent inside an existing idle session and browsing provider
conversation history stay desktop-only.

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
row) and the chat view at any time. Settings chooses which one agents open in on all your computers
that are on, and picks nothing until you answer the question of a first start, so that question
still comes. In the chat, a long press on a message, a finished
answer, or a message that waits for the agent copies it whole, as written, opens it to select part
of it, or reads it aloud in the voice of its language. The answer that ends a turn also has the keys
that copy it and read it aloud right under it. Typing `@` lists your other running agents to
mention, and a long press on one hands its work over instead. The attach key beside the mic adds
photos from the library or other files to your next message; on an iPad you can also drop them on
the chat. A tap on a picture of the chat opens it over the whole screen: pinch or double-tap to
zoom, swipe to the chat's other pictures, swipe down to close it, and Share saves or sends it.

### Talking in chat
In the chat view, the mic key beside Send lets you talk instead of typing. Your words appear as your
next message while you speak, after any words you typed, and the message sends after a long pause,
so you can stop to think; Send sends it without waiting for the pause. While the agent asks a
question, only Send answers it with your words. While you talk, the mic key turns into a stop key:
stop, or tap the words to change them, and words that did not go out stay in the composer. Speech
turns into text on the device, so no audio leaves it, and replies stay text. A device that can't
turn speech into text in any of your languages shows no mic key.

### Full-screen canvas
The canvas opens full screen on demand and never interrupts you automatically. When an agent shows
or updates something, a banner names the item so you can tap to open it.

In the shared browser, pinch to read a detail and use two fingers to move around the page.
Only your view changes; everyone else keeps their place.

On a session of one of your Macs, the canvas can show that Mac's screen. One finger taps, drags,
and scrolls as in the shared browser, and two fingers zoom and move the view. Text copied on the
Mac is on your clipboard too, and pasting there brings your clipboard along.

With Trackpad on, slide to move the pointer, tap to click, hold and move to drag, or tap with two
fingers to right-click. Two fingers scroll at the pointer even when zoomed in. Pinch to zoom. When
you control the desktop, moving the pointer towards an edge brings more of the desktop into view.

While the iPhone or iPad runs hot, the shared browser and the screen show a softer picture, and a
sharp one again once it cools down.

### The bar of a narrow screen
A narrow bar shows icons without names. Sessions always has the first key. A setting chooses up to
three places after it, in your order (Notes, Dosi and Projects at first), and whether More or
Settings has the last key. The page of the last key lists the places with no key. A wide iPad screen
shows each place as a tab with its name and has no More.

### Notes
On a narrow screen, Notes is a place of the bar when it has a key there, and else a sheet that
opens from the page of the bar's last key. On a wide iPad screen it is one of the tabs, and an
Apple Pencil draws wherever the page is empty. A copy from the page, or Escape, lowers it, and the
place then gives way to Sessions, where a copied prompt is going. While nobody is signed in, a
device that kept a notebook has a **Notes** key on the sign-in pages, which opens the notebook as
a sheet that stays up when the sign-in comes back.

### Remote Dosi
Dosi runs on your computers. You pick which of your computers to message, in a key above the
composer that shows only when you have more than one computer or the chosen one is offline, and can
attach photos or files to the message. Sharing text, links, photos, or files from another app to Kodosi lets you add
an optional note and tap Dosi or any running session to send it straight there. If the selected
computer is offline while sending files, the attachments stay in the composer for retry. Dosi's page
also follows the canvas of the selected computer's Dosi while it is in front:
a key at the top opens it over the page once it shows something, a banner names what Dosi just
showed, and a step that showed something opens it there.

### Talking with Dosi
In Dosi, the mic key beside Send starts a talk: you speak in English, and Dosi answers aloud. A talk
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
nobody speaks for some minutes. Speech turns into text on the device and Dosi's voice is made on it,
so no audio leaves it. A device that can't turn English speech into text shows no mic key in Dosi.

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
