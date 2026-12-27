# Getting started

**English** · [Deutsch](de/GETTING_STARTED.md) · [Ελληνικά](el/GETTING_STARTED.md) · [Español](es/GETTING_STARTED.md) · [Français](fr/GETTING_STARTED.md) · [Italiano](it/GETTING_STARTED.md) · [日本語](ja/GETTING_STARTED.md) · [한국어](ko/GETTING_STARTED.md) · [简体中文](zh-Hans/GETTING_STARTED.md)

[Download Kodosi](../README.md#get-kodosi) for your computer. Shortcuts below use macOS keys; on
Linux and Windows, replace ⌘ with Ctrl+Shift unless noted otherwise.

## 1. Sign in

Open Kodosi and click **Sign in** at the bottom of the sidebar. Kodosi opens your browser to sign
in. From a terminal, you can run `kodosi auth login` to get a device code you can enter in any
browser.

You can run local sessions without signing in. Sign in to connect your other computers, add
friends, and use projects.

## 2. Start an agent

Press ⌘N (or click **New**) to open the launcher. Pick an agent and a folder, optionally
choose an account, model, and effort level, enter an initial prompt, and press Return. Kodosi
types the launch command into a new shell.

<p align="center"><img src="media/launcher.webp" width="714" alt="The Mac launcher with Claude Code, a folder and an initial prompt. Chat is selected next to Start."></p>

If an agent isn't installed yet, the launcher shows its install command.

### Quick ways to open sessions

- Press ⌘D (Ctrl+Shift+O on Linux and Windows) for a plain shell in the selected session's folder.
- Press ⌘T (Ctrl+Shift+T) to open a new session using the selected session's agent, account, and
  settings.
- Click the `+` button next to a folder in the sidebar to start another session with the agent
  already running in that folder, using the same account and settings (or a plain shell if none
  is running there).

### Keyboard shortcuts

Shortcuts match Ghostty defaults and can be customized in **Settings › Shortcuts**:

- ⌘1 through ⌘9 (Alt+1 through Alt+9 on Linux and Windows): switch to a session by position.
- ⌥⌘ + arrow keys (Ctrl+Alt + arrow keys): move to an adjacent session.
- ⌘W: close the selected session.
- ⌘F: find words in the chat you work in.
- ⌥⌘C, ⌥⌘B and ⌥⌘G (Ctrl+Alt+C, B and G): switch a session between chat and terminal, show or
  hide its canvas, and switch between single and grid view.
- ⌘↑ and ⌘↓: jump between shell prompts in zsh and modern bash (not macOS's built-in bash 3.2).

### Permissions, verbosity, and fast mode

- Agents start unrestricted by default, so they can edit files and run commands without prompting.
  Antigravity CLI is the exception: it starts in its own auto mode, which still asks before
  irreversible actions. On Mac, click the current permission mode next to the model. On Linux
  and Windows, click **More**. Choose **Ask** if you want to approve actions first.
  **Auto** lets the agent's own safety check approve what's safe and ask you about the rest.
- In the same menu, you can set the output verbosity for Claude Code, Codex, and Antigravity CLI in
  its terminal (they default to **Quiet**).
- Claude Code and Codex support a fast mode (faster responses at higher cost), toggled alongside
  the model and effort pickers. Fast mode applies only to that launch and resets to off next time.
- For Copilot CLI models that offer a longer context window, pick it when you start a session. A
  longer window often costs more; **Auto** keeps Copilot's own choice.

### Accounts and live switching

- Adding a new account gives it an isolated config folder, such as `~/.claude-work`. Kodosi also
  detects accounts defined via shell aliases, like `alias cw='CLAUDE_CONFIG_DIR=~/.claude-work claude'`.
- While an agent is running, use the header's actions button (two sliders) to switch its model,
  effort, context window, fast mode, and (for supported agents) permissions without restarting.
  Kodosi sends the agent's own slash command once the current turn finishes; Copilot CLI changes
  its effort and context window through its chat. Note that Claude Code remembers model, effort,
  and fast mode changes for future conversations too.
- When you rename a session, Claude Code and Copilot CLI rename their conversation too, and a
  session that you named starts them with its name, so their own lists of conversations match.

### Links, images, worktrees, and themes

Hold ⌘ and click a link (Ctrl-click on Linux and Windows) to open it in your default browser on the
device you're using; hold Shift as well if the running program captures the mouse. On iPhone, tap a
link (disabled while a program captures the mouse). Kodosi asks before handing a link to another
app and blocks `localhost` URLs from remote computers. A file that could run when opened, or that
is on another computer, shows on the session's canvas instead.

To share a screenshot or image with an agent, paste it with ⌘V (Ctrl+Shift+V on Linux and Windows,
or Paste on iPhone). Kodosi saves it on the session's host machine and pastes its file path so the
agent can attach it, showing upload progress for remote sessions. An agent's own paste shortcut
(such as Ctrl+V in Claude Code) still reads the clipboard of the machine where the agent runs.

To give an agent any other file, drop it on the terminal or paste a copied file. In a session on
your own computer, Kodosi types the file's path; in a session on another computer, it first sends
the file there, up to 32 MB per file, and types the path of the copy, which the session keeps until
it closes.

To give an agent an isolated copy of a Git repository, hover the repository folder in the sidebar,
click the branch button, and enter a branch name. Kodosi opens the session in a new Git worktree,
and removes it automatically when the session closes if nothing changed. You can configure where
worktrees are stored in **Settings › Terminal**.

The session's header shows how many lines the branch added and removed. Click the numbers to see
the changes on the canvas.

Each terminal is light or dark like Kodosi on its host computer, on every device viewing it.
Programs inside the terminal receive theme notifications, so tools like Claude Code (with `/theme`
set to Auto) adapt automatically. If you prefer dark terminals while Kodosi itself is in light
mode, turn on **Keep terminals dark** in **Settings › Terminal**.

### Notes

Press ⌘P, or choose **Notes** from the menu beside your account, to open
your own notebook in a window of its own. It stays open beside your sessions until you close it, and
on a Mac or a Windows computer the pin at its top keeps it above your other windows. On a phone, it
has its own icon in the bar, and **Settings › Next to Sessions** chooses which places have an icon
there and in what order. On an iPad or an Android tablet, it's one of the tabs. Your notes are yours
alone: they're end-to-end encrypted, stay in sync across your devices, and nobody you share a
session or a project with can see them.

On a Mac, right-click the Kodosi icon in the Dock and choose **Open Notes** to bring the
notebook window to the front.

A computer has its notebook before you sign in, and the notes you write there join your account when
you do. Your notes also open with no connection and after you sign out: they stay on that device and
sync again once you're signed in.

- **Notes** lists what you write. Click **New note**, or press ⌘N (Ctrl+N on Linux and Windows).
  You can name the note now or later. **Add category** files the note, the menu
  beside **New note** shows one category, and the magnifier searches all your notes. In a note's
  **More** menu, **Pin note** keeps it at the top of the list and **Remove note** removes it.
- **Calendar** has a page for each day. Write what the day is for and your tasks below it, and move
  between days in the month, with the week row at the bottom, or on a phone or a tablet with the
  arrows beside the date. Tasks you leave open move to today the next time you open your notes.
- Start a line with `[]` and a space to make it a task. Click a task's box, or press ⌘Return
  (Ctrl+Enter on Linux and Windows), to check it off.
- Type `/` at the start of a line to add a heading, a list, a table, a quote, a code block, a
  divider, a sketch, a file, or the date and time. **Attach file** adds pictures and small files
  that sync with the note; on a computer, a bigger file is added by its name and its place on that
  computer, and **Show in folder** on its card shows it there.
- **Draw** brings three pens out beside the page, on a phone in a row under its title. Each keeps
  its own tip, color and width: click one to take it, and click it again to change it. The eraser,
  the lasso, the shapes and the paper are next to them. On a computer you draw with a mouse or a
  trackpad, and on an iPad or an Android tablet a pen draws on any page, also beside the words. The
  button at the top right leaves only the page, and brings the rest back.
- To ask an agent, use the bar with the **K** at the bottom of a note. The page goes along with your
  question, handwriting included, so you can also write the question on the page itself and just
  click **Ask**. Select text or circle strokes with the lasso to ask about that part only. Click the
  name in the bar to pick Dosi, one of your sessions, or **New session…**. Turn on **Sketch** to get
  a drawing for an answer. Keep writing while the agent works: the answer lands below your writing,
  and **Undo** takes it out again.
- Choose **Put away** to fold the bar into a small button with the **K** and the agent's name.
  Click it to reopen the bar. This device remembers your choice for all notes and calendar days.
- In a note's **More** menu, **Add from the canvas** puts a sketch or picture that an agent showed
  you on the page. **Replace sketch** leaves your handwriting in place. On pictures, the eraser
  removes only your marks.
- **Share** in the same menu copies the note, or the text you selected, as Markdown or as plain text
  and exports it as a `.md` file, and **Import .md** below the list turns Markdown files into notes.
- **Use as prompts page** in a note's **More** menu makes the note a list of prompts. Write a name
  with the prompt below it, and leave an empty line between prompts. Click the copy button beside a
  name, or press ⌘C (Ctrl+C) with nothing selected, to copy the prompt. On a computer the notebook
  stays open; on a phone or a tablet it gives way to Sessions, so you can paste the prompt straight
  into a session.

### Closing, quitting, and macOS permissions

Every session is a real shell running on its host computer. **Minimize** hides a session while
keeping it alive; **Close** terminates the shell and its child processes. Closing the app window
leaves Kodosi and your sessions running in the menu bar or system tray (except on Linux desktops
without a system tray, where closing the window quits Kodosi). The first time you close it while
sessions run, Kodosi asks whether to keep running or quit. You can change window-close behavior in
**Settings**.

When you quit Kodosi, your sessions stop, and Kodosi saves their screen state locally on your
machine (never on the server). The next time you open Kodosi, your sessions reopen in the same
folders, projects, and stage positions with their prior screen and scrollback above a fresh prompt
(scroll up on Windows to see it). Claude Code, Codex, and Copilot CLI automatically resume their
conversations, and on macOS and Linux they also keep your chosen model, effort, fast mode,
permissions, and verbosity. If Kodosi can't identify which conversation an agent was running, the
agent lists its conversations so you can pick one.

Kodosi installs updates by itself while nobody uses it, no agent is busy, and no other program runs
in a terminal. To choose the moment yourself, turn off **Update automatically** in **Settings ›
General**. When you restart for an update yourself, agents that were in the middle of a task carry
on afterwards. After any other stop, such an agent waits until you press **Continue** on its
session.

On macOS, programs inside Kodosi inherit the macOS permissions granted to Kodosi, just like in any
other terminal app. If macOS blocks a program from modifying another app, enable Kodosi under
**App Management** (accessible from **Settings › General**). You can also grant **Device Control
and Data Access** (called **Accessibility** before macOS 27) and **Screen & System Audio
Recording** there for tools that automate apps or capture the screen.

## 3. See which agent needs you

Each session's icon shows its current status:

| Indicator | Meaning |
| --- | --- |
| Warm light orbiting the icon | Working (a filling ring shows percentage progress when reported). |
| Hand, question mark, or key | Waiting for your approval, answer, or sign-in. |
| Green check | Done. |
| Yellow warning triangle | Failed. |

The check and warning clear as soon as you open that session on any device.

When a session starts waiting, finishes, or fails, Kodosi notifies you once on the device you're
actually using:

- If Kodosi is in focus, you just see the status indicator.
- If you're using another app on a computer, Kodosi shows a desktop notification there.
- If you're away from all your computers, Kodosi sends a push notification to your phone. If a
  waiting session is still unseen when you step away from your computer, it forwards to your
  phone then.

Only waiting sessions play a notification sound. You can mute notifications per device in
**Settings**. A phone or tablet asks whether Kodosi may notify you the first time you leave a
session on it. Programs report status using the
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) or standard
terminal progress sequences; programs that don't report status simply show no indicator.

### Chat view

Sessions running Claude Code, or Codex and Copilot CLI launched through Kodosi, also offer a
**Chat** view in the session header. Chat displays your messages, the agent's replies and tool
activity, and any pending questions with clickable buttons. You can reply or stop the agent right
from chat; if you type custom text while it's asking a question, it tells the agent what to do
instead. Everything you do in chat happens in the underlying terminal as well.

Agents that support chat open in **Chat** by default. To start in **Terminal** instead, use the
switch next to **Start** on Mac or **More › Opens in** on Linux and Windows. You can also change
**Opens in** under **Settings › Agents** on your computer. On a phone or tablet,
**Agents open in** in Settings changes the view for all agents on your online computers.

On Mac and Linux, Antigravity CLI uses separate conversations for chat and terminal. Choose
before you start. Sign-in still happens in the terminal.

To send pictures or other files with your message, paste them into the message field, drop them on
the chat, or pick them with the attach button on iPhone, iPad and Android. Kodosi compresses
pictures before they go and sends other files as they are. The copy button under the answer that
ends a turn copies that answer as written, and on a computer, pointing at a message of yours shows
the same button beside it. On a phone or tablet, touch and hold any message, also one that still
waits for the agent, to copy it.

The chat shows your pictures, those pasted into the agent's terminal and those the agent draws.
To see what a tool showed the agent, look under the steps summary. The first two pictures appear
there even with the steps closed. Click or tap **+3**, for example, to open the first of three more
pictures. If a tool reports only the name of an image file it read or wrote, you see the name
instead. Click or tap a picture to enlarge it, then use the arrow keys or swipe to see the others.

In chat, type `@` to mention another of your running agents so the two can talk: Kodosi tells the
chat's agent who that agent is and how to message it. To hand an agent's work to the chat's agent,
drag that agent's session onto the chat and choose **Hand off**, or touch and hold the agent in the
`@` list on a phone. The chat's agent reads the other agent's conversation and carries on with the
work; the other agent gets no message.

With Claude Code, the gear under the message field, or `/config`, opens Claude Code's own settings.
Claude Code checks and saves each change, and says why when it doesn't take one.

With Copilot CLI, the chat's usage view also shows the AI credits that the conversation used, and
its limit when you set one in Copilot CLI.

On Mac, iPhone, iPad and Android, select the mic beside the message field to dictate. Select ✓ to
keep the words in your draft or × to cancel just this dictation. A long pause or leaving the chat
stops the mic and keeps the words you see. Review the draft, then choose **Send**. Dictation
never sends automatically. By default your device turns speech into text and the audio stays on
it.

For multilingual speech, sign in and turn on **Use Soniox for speech** in Settings (General on Mac).
Enter your own Soniox project key and its region. Allow real-time speech-to-text, text-to-speech and
model listing. Choose **Check and enable**. Your key and choice sync encrypted to your approved
devices. Soniox receives the audio you dictate or transcribe and the text it speaks, including
Dosi's replies, and bills you directly. Turn it off to return to local speech. Takeover stays local.

## 4. See what an agent shows on the canvas

Agents can display HTML pages, Markdown, images, PDFs, Office documents, spreadsheets,
presentations, or running web apps on a **canvas** beside the session, and drive a shared
browser. By default, the canvas opens automatically when the agent shows or updates something
while you're viewing that session (unless you closed it). To open it only yourself, turn off
**Open the canvas by itself** in **Settings › General**.

Claude Code, Copilot CLI, and Antigravity CLI know how to use the canvas even when launched
manually, and Codex, Cursor, and OpenCode know when launched by Kodosi (OpenCode on macOS and
Linux). For any other agent, tell it to run `kodosi skill canvas`.

Once the canvas has content, the session header adds buttons for **Files** and **Browser**, with a
copper dot whenever something is new:

- Click either button to open the canvas beside the session.
- The open canvas lists **Files**, **Browser**, and, where the computer can show one, **Screen**. A
  fainter button holds nothing yet. Click **Browser** to open the shared browser. If **Files** is
  empty, open it and choose **Add a file** to bring up the file picker. The `+` after the file tabs
  adds another, as does dragging a file onto the canvas. An added file is also copied into the
  session's folder.
- Choose **More room for the canvas** in the session's actions menu to let the canvas take over the
  stage while shrinking the session into a corner. **Side by side** in the same menu, or a click on
  the small session, brings it back.
- On iPhone, iPad and Android, the canvas button is in the session's bar, and a banner names each
  new or updated item. Tap the banner to open the item.

### Code on a computer

In **Settings › General › Code**, turn on **Show Code in Canvas**. Choose **Code** on the
session’s canvas to browse files, review Git changes or inspect a commit. Click into a file
and type. Kodosi writes the file on the computer running the session half a second after your
last key. In a file with changes, **Changes** shows its diff in
place. Press it again for the file.

Your agent opens Code only when you ask. It can highlight lines with
`kodosi ide file src/retry.ts --lines 16-18`, show changes with `kodosi ide diff` or open the
latest commit with `kodosi ide commit HEAD`. Agents on a computer know these commands only
while Code is turned on there.

Code follows the file on the session computer. If an agent or another session changes it while
you type, the latest file takes its place, and keys that were not written yet are gone. Cmd+S
on Mac or Ctrl+S on Linux and Windows writes at once.

Keep Code open while it says **Waiting to save**. Kodosi retries when the connection returns
or the commit finishes. Closing Code discards any unsaved text. If the connection fails
during a commit, check Git before trying again.

Right-click a name to find its definition or implementation in this folder. While editing,
press F12 for the definition or Alt+F12 for the implementation. Code uses a language tool
on the session computer for exact results. While it loads or if it’s missing, you can choose
a possible match by name. Press Escape to cancel. If you install the suggested tool, choose
**Retry** without leaving Code.

A language tool can take gigabytes of memory in a large project while it runs. To read without
one, turn off **Jump with language servers** in **Settings › General › Code**. A jump then lists
possible matches by name and starts nothing. **Ask the language server** in that list gets one
exact answer.

### Live documents and pages

- Documents (`.docx`), spreadsheets (`.xlsx`), presentations (`.pptx`), PDFs, and text files are
  live: you, anyone sharing the session, and the agent can edit them simultaneously while they
  stay regular files on disk. When a document contains tracked changes, the toolbar includes a
  control to accept or reject them. Under **Settings › Documents**, you can toggle individual
  viewers, switch between paginated and flowing text views, and enable dark pages in dark mode.
- HTML pages on the canvas run completely offline with no network access. Links in pages,
  documents, sheets, slides, and PDFs open in your own browser under the same safety rules as
  terminal links (⌘-click or Ctrl-click inside editable views; regular click elsewhere; tap on
  iPhone). Internal links to slides or cells jump straight there.
- Highlight text on a page or in a document and click **Ask about this** to send the file name and
  selected text straight into the terminal, or into your next message in chat view, so you can type
  your question.
- To show an agent what you mean, click **Mark up** (the pencil) at the top of the canvas and draw
  on the page, document, picture or shared browser in front of you. Everyone who looks at the same
  thing sees your red marks and can draw too. Add a few words if you like and click **Ask**: the
  agent gets pictures of what you marked. On a phone or tablet, one finger draws and two move the
  page. Click **Mark up** again, or press Escape, to put the marks away on your device only. A dot
  on the button means that marks are waiting there.
- Right-click a file tab (or long-press on mobile) to save a copy, remove that file or all files
  from the canvas, or move the file to the host computer's Trash.

### Record a meeting on a Mac

In any agent session running on your Mac, try “Record this Zoom call and take notes. Everyone knows
we're making a transcript.” Or click **Record meeting** (the waveform) in the message bar of the
session's chat or beside Dosi's mic, or choose **Session › Record Meeting…** in the menu bar. Choose
the call app, **All sound of this Mac**, or **People in this room** and confirm everyone knows. With
Soniox on, start in the Mac app and confirm everyone agrees to send audio to Soniox, or choose
on-device speech for this meeting. For local speech, Kodosi downloads the speech models the first
time you open the picker. On a hotspot or in Low Data Mode, it waits until you start.

Follow the transcript on the canvas. On calls, **You** marks your microphone. In a room, every
voice gets a number. Click **Stop** in the recording bar or ask the agent to stop. Sleep and
quitting Kodosi also end the recording. Turn off **Write notes at the end** before you start if
you only want the transcript.

### Shared browser

- Click and type inside the shared browser just like a normal browser. The agent sees the same
  pages and logins, and the output of its next browser command tells it that you used the browser.
- Right-click selected text in the shared browser (or long-press it on mobile) and choose
  **Save to Notes** to add it at the end of today's page in Notes.
- After 10 minutes of inactivity, the browser sleeps, and its tabs open again when you or the
  agent use it. The very first time you open a shared browser on a computer, Kodosi
  downloads Kodosi Browser automatically, so it takes a moment.
- To reuse your existing browser logins in private sessions, click **Copy…** next to a browser in
  **Settings › Browser**. Click **Remove** to clear what you copied, or **Remove All** to wipe all
  logins and site data across private sessions. On macOS, if the OS restricts access to a
  browser's data (such as Safari), click **Allow…** next to that browser to grant Full Disk
  Access.
- Sound starts off. Use the speaker icon to hear the active tab on this device. If a video is
  already playing, you may need to pause and resume it. Playback controls affect everyone.
  Switching tabs turns sound off again.
- Use the key icon for sign-in options. Passkeys stay in the original browser. Enter the exact
  domain to copy just that site, or select **All sites**. Agents in private sessions on this
  computer can use copied sign-ins.
- **Block ads and trackers** is on by default in **Settings › Browser**. Click the shield in the
  address bar to see what was blocked on the current site or turn blocking off for that site, and
  manage exceptions under **Excluded sites** in **Settings › Browser**.
- Also in **Settings › Browser**, **Form predictions from Google** lets Kodosi Browser ask Google
  what the fields of a form are for, and **Cross-site cookies** let a site shown inside another
  site's page, such as a YouTube video, recognize you there. Both stay off until you turn them on.
  Kodosi Browser starts again when you change one, and its open pages load again.
- Anyone with access to a session sees its canvas and shares its browser. Closing the session
  clears its canvas and discards shared-session browser logins.

### A computer's screen

- To see and control a computer from your phone or another computer, turn on sharing on that
  computer: **Let my other devices see and control this Mac** in **Settings › General** on a Mac,
  or **Let my other devices see and control this computer** in **Settings › General** on Linux and
  Windows.
  - On a Mac, viewing the screen requires screen recording permission. Controlling the Mac needs
    a separate permission. For either, **Allow…** in the same settings or on that Mac's canvas
    opens the right pane in System Settings.
  - On Linux, sharing works with KDE Plasma 6 and GNOME on Wayland, and with every desktop on X11,
    such as Xfce, also one that you reach over RDP or VNC. On KDE and on X11, turning sharing on is
    all it takes; GNOME asks once whether Kodosi may share the screen and remembers your answer. A
    server without a desktop has no screen to share, so your other devices don't offer it. If you
    are not signed in to a desktop on a computer that has one installed, Kodosi starts your desktop
    on a virtual screen when you open the screen, with no question at that computer. The virtual
    screen needs Xvfb. It ends, and closes its apps, when you log out of it, some minutes after no
    device watches it, or when Kodosi quits; Kodosi doesn't restart for an update while it runs. If
    the desktop's screen lock locks it, unlock it with your password or turn the lock off in the
    desktop's settings.
  - Windows needs no permission. Kodosi can't control programs that run as administrator, and
    the screen shows as locked while Windows asks for administrator approval. The icon that says
    who watches may sit behind the ^ in the taskbar until you pin it.
- Open the canvas of a session on that computer and click **Screen** (on iPhone, choose **Open
  Screen** in the session's actions menu), or let its agent run `kodosi show screen`. Pick another
  display or, on a Mac, a single window above the screen, pinch to zoom in, and point, click, and
  type as if you sat at the computer. Shortcuts work by the letter you press, and ⌘ works as Ctrl
  on Linux and Windows. Text you copy there lands on your device, and what you paste comes from
  your device.
- When the screen can't show, it says why in one line: the computer is locked, asleep, offline, on
  another account, or not sharing. It shows again by itself once that changes.
- Only your own devices see the screen, even in a session that you share with friends. While someone
  watches, the computer's menu bar or system tray says which devices watch, or a notification does
  on an X11 desktop without a tray, with a button that stops the sharing until someone at the
  computer turns it on again.

### Use a native app

Ask the agent in a private session to use an app. It finds the computer and window itself.
To work on another computer, name it in your request. On another device, **Watch** shows the
window. Click or type in it to pause the agent. **Resume** lets it see your changes and continue.
**Stop control** leaves the app open.

To direct Kodosi yourself on a supported Mac, bring the app forward, then choose
**Menu** > **Takeover**. You don't need a running agent. Type “Where is Dark Mode?” in the bar.
When the pointer shows you the switch, type “Turn it on”. Use the microphone or ⌘D to speak
instead. A new instruction replaces a pending one. “Stop” leaves the bar open.

In the session terminal, `kodosi desktop use "Editor"` selects a window and reads its controls.
For multiple matches, use `kodosi desktop windows --find "Editor"`, then
`kodosi desktop use @REF` with the matching reference. `kodosi skill desktop` lists the commands.

## 5. Ask Dosi

Dosi coordinates your other agents. Turn on **Use Dosi** in **Settings › Dosi**, then click Dosi's
face at the bottom of the sidebar (or press ⌘J) to open the chat.

In Dosi's settings, choose the agent (Claude Code, Codex, or Copilot CLI), account, model, and
effort level. On your phone, tap the gear at the top of the chat to change these settings for the
selected computer.

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="media/dosi-still.webp">
    <img src="media/dosi.gif" width="354" alt="On a phone, you ask Dosi to add the northern lights to a picture on your Mac. The new picture appears beside the original.">
  </picture>
</p>

Ask Dosi what needs your attention, or tell it to handle something. It can inspect your sessions
and projects, answer prompts, start or close sessions, and relay messages. When a decision is
needed, Dosi presents buttons for choices alongside a box to reply in your own words.

Your conversation with Dosi stays in sync across all your devices. On iPhone, iPad and Android,
choose a computer above the message field. By default, Dosi uses the one that replied last.
Messages sent to an offline computer queue up until it comes back online, and you can cancel a
queued message with **Do not send**.

You can attach photos and files to a message to Dosi by pasting, dropping, or picking them with
the attach button; Kodosi sends them to the chosen computer before sending the message.

Dosi has a canvas of its own, the same canvas that a session has. When Dosi shows a file, a page,
a website, or a screen there, the step in its answer names it: click the step to open it. The
**Canvas** button at the top of Dosi's panel opens and hides the canvas, and a dot on the button
marks something new. If Dosi runs on more than one of your computers, pick the computer at the top
of the canvas. On iPhone, iPad and Android, the canvas button is at the top of Dosi's page, and a
banner tells you what Dosi just showed. **Ask Dosi about this** puts what you look at into your
next message to Dosi. Only you see Dosi's canvas.

Dosi keeps a memory file of what matters about you: who you are, how you like things done, where
things are, and rules to follow. Edit it under **Memory** in **Settings › Dosi** on your computer,
or directly in `~/.kodosi/dosi/MEMORY.md` (up to 200 lines and 12 KB). It syncs to all your
computers, encrypted so that only your devices read it. After some hours of silence, Dosi starts
fresh: it keeps its memory and the last messages, and it searches the earlier conversation when you
ask about it. A small **Fresh start** mark shows the place.

Dosi comes with skills for common jobs. Ask it for a morning brief, a recap of the day, or a review
of what a session did, or tell it to hand work to an agent or to tidy up your sessions.

On iPhone, iPad and Android, tap the mic next to Dosi's message field to talk with Dosi: you speak
in English by default, and Dosi answers aloud. It waits for you to finish your thought, and you
can speak over it to stop it. The talk goes on with the screen off and while you use another app, so you can
keep the phone in a pocket and talk through a headset. To start a talk without opening Kodosi, say
"Talk with Dosi in Kodosi" to Siri on iPhone or iPad. On Android, touch and hold the Kodosi icon and
tap **Talk with Dosi**, or add the **Talk with Dosi** tile to Quick Settings. While you talk, the
lock screen shows Dosi with a key that ends the talk. Short sounds tell you when Dosi listens, when
it took your words, and when the talk ends. While you talk, Dosi also tells you when one of your
sessions starts to wait for you, is done, or failed. Say "stop" to stop Dosi, "say that again" to
hear its answer again, and "goodbye" to end the talk. The talk also ends when you tap the stop key,
when you go to another page of Kodosi, when your headset disconnects, or when nobody speaks for a
few minutes. By default your device turns speech into text and makes Dosi's voice, so no audio
leaves it.

The status line next to Dosi's face shows when it's working, replied, or waiting on a question. If
no agent is installed on that computer yet, it displays **Set up Dosi** and opens **Settings ›
Dosi**, where **Install** adds one. To disable Dosi on a computer, turn off **Use Dosi** in **Settings › Dosi**.

## 6. Add your other computers and phones

Sign in on a new computer with the same account. It displays a verification code, and your existing
devices prompt you to approve it. Click **Approve** on an approved computer and enter the code, or
scan it from an approved phone.

Adding a phone or tablet takes one scan: on an approved computer, open **Settings**, click **Show
a code** under **Add a device**, and scan it with the new device. Once approved, all your
computers' sessions show up everywhere.

### Starting sessions remotely

To launch a session on another computer, pick that computer on the right side of the launcher bar.
Each computer remembers up to 48 recent folders. Search by name or path, or use
**Choose a folder…** to browse from the home folder. The up arrow goes to the parent folder.
The button at the bottom selects the folder currently open.
On iPhone and iPad, tap `+` in **Sessions** or next to a specific computer. The
target computer needs Kodosi open (or `kodosi host` running in a terminal).

When two of your devices can reach each other directly, session and browser traffic flows peer to
peer for lower latency. On a local network, macOS, iOS, and Android prompt once for local network
permission; if declined, traffic falls back to the relay server.

### Sleep and staying awake

A computer doesn't go to sleep by itself while an agent works in one of its sessions, and it can
sleep again a few minutes after its agents stop. An agent that waits for your answer doesn't keep it
awake. To change this, choose **Machines** from the menu beside your account, pick the computer,
and set **Stay awake**: **While agents work**, **Always**, or **Never**. A right click on a computer
in the sidebar offers **Machine settings**, which opens **Machines** at that computer. On a
phone, open **Machines** from **More** or from its icon in the bar, and tap a computer to open
its page. **Always** keeps a computer awake only while it is plugged in; on battery, it stays awake
while agents work. You can still put a computer to sleep yourself.

To put another of your computers to sleep, click **Sleep…** on it in **Machines** (on a phone, on
its page). Its sessions pause until it wakes. When nothing could wake it again, Kodosi says so
first. **Machines** also shows the agents that each computer has and their versions: **Install**
puts an agent on that computer, and **Update** brings it to its newest version. If one fails,
**Run in a session** opens a session on that computer with the command, so you see what it says
and can answer it.

### Waking a computer

To wake a sleeping computer, click **Wake** on it in **Machines** (on a phone, on its page), on
one of its sessions, or in the computer list of a new session. The wake signal must come from
inside the network of the sleeping computer. Kodosi sends it from the device that you use when that
device is on the same network, and otherwise from another of your computers there that is awake. An
iPhone or iPad always asks one of your computers.

A computer wakes through a network cable, not through Wi-Fi, and only with Wake-on-LAN turned on.
**Machines** shows whether Kodosi can wake each computer.

A Mac sends the wake signal only if Kodosi may use the local network. Allow it in System Settings,
in **Privacy & Security**. On Android 17 or later, a phone or tablet needs the same: turn on **Local
network** in Kodosi's **Settings**, which Android calls **Nearby devices**.

To be sure, click **Check…** beside **Wake from sleep** on a computer that is awake, in
**Machines** (on a phone, on its page). Kodosi puts it to sleep, wakes it and keeps the result: a
check mark shows there after a wake that worked. Stay near the computer for the first check: if it
doesn't wake, wake it by hand. A Windows PC with Modern Standby has no **Check…**, because Windows
does not show apps when it sleeps.

### Recovery keys

Create a recovery key in **Settings** and store it somewhere safe. If you ever lose all your
devices, sign in on a new one and select **"Use my recovery key"** to keep your friends and
projects. Remove lost devices from any remaining device; if a device was stolen, generate a fresh
recovery key afterward too.

## 7. Work with friends

Open **Friends** from the menu beside your account. Send your invite, or paste a friend's invite
or username. Using an invite lets Kodosi verify your friend's identity automatically. On
mobile, you can display your invite as a QR code for a friend to scan with their camera or inside
Kodosi; they still confirm trust before the request is sent.

<p align="center"><img src="media/friends.webp" width="900" alt="The Friends page showing two verified friends."></p>

### Sharing a session

Open the actions menu in a session's header, click **Share**, and select friends or projects.
Anyone you share with gets full control with your OS permissions on that machine. Your other
sessions stay private. You can share from any of your devices, including your phone, while the
computer that runs the session is online. Kodosi asks you to confirm each time someone new gets
access.

### Projects

A project pulls together sessions from any folder or computer alongside a shared chat and task
list. Click `+` next to **Projects**, then start sessions inside the project (or share existing
ones into it) and invite friends when ready.

<p align="center"><img src="media/project.webp" width="900" alt="Claude Code updates the watering schedule for the community garden. In the project chat, Codex confirms every weekday is covered."></p>

- A session in a project goes to the members who are friends of its owner, and each member can
  share their own. If someone shares sessions there and you are not friends yet, the project says
  so and offers to add them. People who join later immediately see the full chat history and the
  sessions of their friends. Files remain on each session's host computer.
- Create tasks up for grabs, claim them, release them, close them with a summary note, or reopen
  them.
- Link GitHub or Gitea repositories to sync issues with tasks: updating a linked task updates the
  underlying issue. GitHub uses your `gh` login or Git credential helper; Gitea uses the Git
  credential helper or `KODOSI_GITEA_TOKEN` with `KODOSI_GITEA_URL`. Credentials never leave your
  machine.
- Mention a session in chat with `@<session-name>` to deliver your message (tagged with your
  name and project) straight to the agent running there; the agent decides how to respond. Claude
  Code, Copilot CLI, and Antigravity CLI inside Kodosi (plus Codex, Cursor, and OpenCode when
  launched by Kodosi, with OpenCode on macOS and Linux) automatically know they're in Kodosi. Run
  `kodosi skill` to print the [skill](../runtime/skills/kodosi/SKILL.md) for any other agent.
  Inside a Kodosi session, project commands detect the current project automatically; outside,
  pass `--project <name>`.
- Deleting a message you or your agent posted replaces it with a deleted placeholder for everyone.
  **Clear chat** hides history up to that point across all your devices while leaving it intact
  for other members.

## 8. Use the command line

The `kodosi` CLI controls the exact same sessions as the desktop app, and changes show up in the
app immediately.

| Command | What it does |
| --- | --- |
| `kodosi session start --agent claude --prompt "fix the failing test"` | Launches an agent with your last-used settings. Override with `--account`, `--model`, `--effort`, `--context`, `--fast`, `--permissions`, `--output`, and `--chat`. |
| `kodosi session start --directory <repository> --branch <name>` | Starts a session on a new branch inside its own Git worktree. |
| `kodosi session start --computer <computer> --directory <folder>` | Starts a session on another of your computers. Relative paths and `~` resolve against your home directory there. Use `kodosi devices list` to see which computers are online. |
| `kodosi agent list` | Lists installed agents, their accounts, and your last-used settings. |
| `kodosi agent usage` | Shows plan usage and reset times for signed-in Claude Code, Codex, Copilot CLI, and Antigravity CLI accounts, even with no sessions open. |
| `kodosi session list` | Lists sessions with their names and IDs (pass either as `<session>`). |
| `kodosi session read <session>` | Prints the current screen contents. Add `--history` to include scrollback, or `--conversation` to print the agent's conversation as its chat shows it. |
| `kodosi session message <session> "Can you review my branch?"` | Sends a message to the agent in a session, tagged with sender and origin. |
| `kodosi session agent <session> --model sonnet` | Changes a running agent's model, effort, fast mode, or permissions. |
| `kodosi session input <session> --enter "make test"` | Types text into a terminal. |
| `kodosi session keys <session> ctrl-c` | Sends keystrokes to a terminal. |
| `kodosi session wait <session> --until done,failed` | Blocks until the session enters one of the given states. |
| `kodosi session show <session>` | Focuses the session in the app. |
| `kodosi dosi say "What needs me?"` | Sends a message to Dosi (add `--file <path>` to attach files). Use `kodosi dosi show` to print the conversation and `kodosi dosi stop` to cancel a turn. |
| `kodosi show <file>` | Opens a file on this session's canvas, which opens for the people viewing the session. Use `kodosi show <address>` to open a URL in its shared browser, `kodosi show browser` to bring up the browser as is, `kodosi show screen` or `kodosi show window <words>` to show the computer's screen to its owner's devices, `kodosi canvas` to list canvas items, and `kodosi canvas remove <file>` to remove one. |
| `kodosi browser open <address>` | Opens a URL in this session's shared browser (all other agent-browser commands work too). |
| `kodosi skill` | Prints the agent skill for collaborating in Kodosi; `kodosi skill canvas` prints the canvas skill. |
| `kodosi dosi skill` | Prints the skill that lets another agent act as Dosi. |
| `kodosi devices sleep <computer>` | Puts another of your computers to sleep. Its sessions pause until it wakes. `kodosi devices keep-awake` with `agents`, `always` or `never` chooses when this computer stays awake. |
| `kodosi devices wake <computer>` | Wakes a sleeping computer of yours and waits until it is online. `kodosi devices check-wake <computer>` checks that Kodosi can wake a computer. `kodosi devices list` shows whether Kodosi can wake each computer. |
| `kodosi host` | Runs the host independently so sessions keep running after you quit the app. Use `kodosi host stop` to stop a background host. |

`message`, `input`, and `keys` refuse to run while you're actively typing in that terminal.
`message` also refuses while the agent is waiting on a human response.

## If something doesn't connect

- Check that the session's host computer is online with Kodosi running, and that the session is
  still shared.
- A newly added device may still be waiting for approval, or a friend whose identity changed may
  need re-verification in **Friends**.
- After a lost connection, Kodosi shows the current state again. If a remote session shows
  **Offline**, this device can't reach the server; check your network connection. Kodosi
  reconnects automatically, or click **Try again** to retry immediately.
- When a host computer goes offline, its sessions reconnect automatically once it returns (unless
  they closed in the meantime). To remove an offline session from your list, click its `×`:
  **Hide until it's back** hides it temporarily, and **Close forever** closes it permanently once
  the computer reconnects.
- If Kodosi warns that delivery of your input was uncertain, check the terminal screen before
  re-running the command.
