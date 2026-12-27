# Security

**English** · [Deutsch](de/SECURITY.md) · [Ελληνικά](el/SECURITY.md) · [Español](es/SECURITY.md) · [Français](fr/SECURITY.md) · [Italiano](it/SECURITY.md) · [日本語](ja/SECURITY.md) · [한국어](ko/SECURITY.md) · [简体中文](zh-Hans/SECURITY.md)

Session traffic and project content are end-to-end encrypted by your devices, and private keys
never leave your devices unencrypted. The backend routes connections and stores encrypted project
records; it never executes commands or sees their plaintext. For the full threat model,
cryptographic mechanisms, and known limitations, see the [encryption design](CRYPTOGRAPHY.md). No
independent third party has audited this design or implementation yet.

## What sharing grants

Sharing a session gives recipients full control with your OS privileges on that computer.
Sharing a session into a project makes it accessible to all of your friends in that project,
including friends who join later. Because a shared session runs as you, anyone in it can also run
`kodosi` as you and read or modify files on that machine. Only share sessions with people you
trust with that computer.

Kodosi does not restrict what participants or their agents can do inside a shared session or
project. Removing a friend immediately revokes access to your sessions and removes each of you
from projects owned by the other. Blocking a user does the same and prevents future friend
requests.

Kodosi asks you first, in the app of the device where it starts, before any change that lets someone
new into your sessions or projects, including changes the `kodosi` command asks for, such as an
agent's. This guards against mistakes and agents; someone typing in a session you shared acts as
you and can get around it.

Each of your approved devices can control all your sessions, choose who they're shared with, launch
new ones on your other computers running Kodosi, and message Dosi on those computers and use its
canvas (where Dosi acts with the same local access as when you use it directly). Removing a device
revokes its access to sessions and Dosi.

### Canvas and shared browser

Everyone with access to a session can view and edit files on its canvas and use its shared
browser, so only sign in to accounts in a shared browser that every participant should be allowed
to use. Shared sessions never reuse your saved browser logins from private sessions. Shared sessions also
keep ad-blocking controls separate from your computer's settings, so participants cannot turn off
your computer's ad blocker or see your excluded sites. Canvas files are regular files on the host
computer.

Anyone in the session can listen to the active tab. Each device starts muted. Turning on sound
in the browser does not start the host’s microphone or capture sound from other apps.

HTML pages and live document views run inside an isolated frame with no network access, no file
access, and no persistent storage. A shared browser opens no debugging port. Agents reach each of
its windows through a local port that refuses everyone without the secret token of that window.
Sites in the shared browser can save at most one download into the session's folder per user or
agent action, and can only access your clipboard when you explicitly copy.

On Linux, Kodosi only renders pages where Chromium's sandbox can run. On Ubuntu, Kodosi ships an
AppArmor profile permitting the app, its renderer process, and Kodosi Browser to create the user
namespaces Chromium's sandbox requires. For the same reason, the shared browser does not run as
root on Linux.

Kodosi apps don't bundle Kodosi Browser. The first time you open a shared browser on a computer,
Kodosi downloads it from Kodosi's releases on GitHub, and it checks daily for updates in Kodosi's
update feed on `updates.kodosi.com`. Downloads are only accepted if the update feed carries a valid
signature from Kodosi's update key and the file's SHA-256 matches the feed.

### What Kodosi Browser sends to Google

Kodosi Browser is Chromium, which calls these services of Google by itself, none of them with your
cookies:

- Updates of its parts, such as the list of revoked certificates: about every five hours it asks
  `update.googleapis.com` for new versions, and downloads them from Google's download servers
  (such as `edgedl.me.gvt1.com`). It sends the ID and version of each part, its own version, and
  the operating system and processor, but no browsing data.
- Safe Browsing: it keeps lists of dangerous sites from `safebrowsing.googleapis.com`, sending only
  the state of its lists. When a page's address matches a list, it sends the first 4 bytes of a
  hash of the address, never the address. If its phishing check on your computer takes a page for
  phishing, it sends that page's address to `sb-ssl.google.com` to confirm.
- Network time: when it isn't sure of the time, it asks `clients2.google.com`, which tells it
  whether a site's certificate expired even if your clock is wrong. The request carries nothing
  about you.

**Form predictions from Google** stays off until you turn it on in **Settings › Browser**. Then
Kodosi Browser sends `content-autofill.googleapis.com` a hash of each form it shows, made from the
site's name and the names of the form's fields, and Google answers what each field is for. When you
send a form, it also tells which kind of data each field held, never what you typed. Kodosi Browser
never connects to `www.google.com` ahead of a search, and never asks Google, with your Google
cookies, whether Chrome's own address bar may offer AI Mode.

**Cross-site cookies** also stay off until you turn them on in **Settings › Browser**. While they're
off, a site shown inside another site's page, such as a YouTube video or a sign-in button, doesn't
get its cookies there, so it can't recognize you across the sites you visit.

**Block ads and trackers** runs locally inside Kodosi Browser from bundled EasyList and EasyPrivacy
filter lists, so checking requests never contacts a third-party service.

### A computer's screen

Turning on screen sharing in a computer's Kodosi settings lets each of your approved devices see
and control that computer's whole screen, not only its sessions, from the canvas of its sessions.
Friends never see it, even in a session that you share with them, and the video, the input and the
clipboard text travel end to end encrypted like the sessions themselves. On a Mac it takes Screen
Recording and Accessibility permissions, which programs in your terminals inherit like Kodosi's other
permissions. On Linux the desktop grants the sharing to Kodosi through its screen sharing portal
and shows its own notice while the screen is shared. An X11 desktop has no such portal and lets
every program on the desktop see and control the screen, so there turning the sharing on in Kodosi
is all it takes. Kodosi shares only a display of your own account, never one of another account on
the same computer. While someone watches, the computer's menu bar or system tray, or a notification
on an X11 desktop without a tray, says which devices watch; turning the sharing off, or **Stop
sharing** there, ends every view.

On Linux, an account that is not signed in to a desktop does not need this setting. When one of your
approved devices opens the screen, Kodosi starts the desktop of that account on a virtual screen,
which nobody sits at. Your devices can see and control that desktop. This gives them no more than
the terminals of that account already do.

While a device controls the screen, text copied on the computer goes to that device, and a paste on
it gives the computer that device's text. Text that a password manager marks as private stays on
the computer. While the person at the computer uses its mouse or keyboard, viewers' input waits a
moment, and a locked screen stays locked: viewers see that it is locked, not what it shows.

### Native windows

In a private session, the running program can list windows and operate one at a time without
a prompt for each window. Another computer must belong to your account and allow sharing.
Device connections are encrypted. Watching alone sends no input. Clicking or typing in the
window pauses the agent and sends that input. The clipboard isn't shared.
Control ends on lock, sharing the session, restart, five idle minutes or one hour in total.
It also ends when the window closes, is minimized or leaves the visible desktop. On a Mac,
pressing Escape twice in any app ends it.
Stopping cannot erase what a program has read. Tool results may remain in provider history.

If the agent is using another computer, clicking or typing in the window at that computer
ends remote control. A viewer cannot resume it on behalf of the person there.

**Takeover** starts with the microphone off. Speech recognition and exact control matches
stay on the device. Apple Intelligence can interpret other phrases on a supported Mac.
If you choose Copilot Decisions, unmatched phrases and candidate control names go to Copilot
and count against your account's allowance. It receives neither audio nor pictures.

### Speech and agents

Dictation uses on-device recognition by default. If you enable Soniox with your own key, audio
goes directly to your Soniox project in its selected region. On Android, Read aloud uses the
system voice when Soniox is off. Some voices need a network connection.

Dictation creates a draft. A completed spoken turn goes to Dosi on the computer you choose.
Sketch requests go to Dosi or your chosen session. The agent's settings determine whether the
model runs locally or uses a remote service.

### Meeting transcripts

With local speech, an agent can start recording in its own session with `kodosi meeting start`. The
`--everyone-knows` flag confirms that everyone speaking knows about the transcript. Kodosi
doesn't ask again. macOS requires microphone access and, for calls, system audio access.
Programs in Kodosi terminals inherit these permissions.

By default Kodosi transcribes speech on your Mac without saving or sending the audio. It downloads fixed
versions of speech models from Hugging Face over HTTPS. The transcript is a Markdown file on the
Mac. Anyone sharing the session can read it live on the canvas. Dosi's meetings use Dosi's own
canvas. When the agent reads the transcript to write notes, its provider receives the text.

**Use Soniox for speech** sends microphone and selected call audio, language hints and text to be
spoken directly to Soniox in your project's region. Soniox processes the content and bills your
account. The Kodosi server stores the setting and key encrypted for your approved devices, not
the audio. When enabled, start a meeting in the Mac app and confirm everyone agrees to this
transfer, or use local speech for that meeting. Removing a key in Kodosi is not revocation.
If you lose a device, revoke the key in Soniox and enter a replacement.

### Agent versions and installs

**Machines** shows which version of each agent a computer has and whether a newer one is out. To
learn the newest version, that computer asks the agent's publisher, only for the agents it has and
at most every 30 minutes unless you ask it to check again: Claude Code at `downloads.claude.ai`;
Codex, Copilot CLI, and OpenCode on their release pages at `github.com`, OpenCode first at
`registry.npmjs.org`; Cursor at `cursor.com`; and Antigravity CLI at its updater's address on Google
Cloud. Each request carries Kodosi's version and nothing about you, your account, or your sessions.
**Install** and **Update** run the agent's own installer or update command on that computer, and
only your own devices can start them.

## Direct connections

When two of your own devices can reach each other directly, on the same LAN or through NAT
traversal, session traffic travels directly between them with the same end-to-end encryption
instead of going through the relay server. Both devices see each other's IP addresses. When they
cannot, the traffic goes through the relay server over UDP with the same encryption, and neither
device sees the other's IP address.

To discover its public address, Kodosi asks the Kodosi server, which sees that IP anyway.
While searching for or holding either connection (and for one minute afterward), the device
keeps a single UDP port open and only accepts connections from devices that view one of your
sessions.
Sessions shared with other people always go through the relay server, so other users never see
your IP addresses.

## What the service sees

The backend sees account and device records, project membership, project and session metadata,
each session's agent type and reported state (such as working or waiting for approval, never
terminal text), which session holds Dosi's canvas, whether you have viewed that state yet, routing
headers, timing, and ciphertext sizes (except for traffic taking a direct peer-to-peer path). It
also sees per-device activity status (in Kodosi, in another desktop app, or idle) so notifications
route only to an active device. It does not see how your computers wake: their network addresses
and wake settings travel only between your own devices, encrypted end to end.

Your notes are stored the way project content is: your devices encrypt and sign them, and the
backend keeps only ciphertext. It can still tell which weeks have notes, how much each week or page
holds, and when that changes, but not what they say. Each device also keeps a copy of your notes in
its own storage, and the copy stays there after you sign out. Deleting your account deletes your
notes from the backend, and each device keeps its copy. On the device where you delete the account,
that copy becomes notes with no account, which join the account that signs in there next. Starting
a fresh identity deletes them from the backend as well, and each device that you approve again
brings back the notes it kept.

Your conversation with Dosi, Dosi's instructions, and Dosi's memory file are stored the same way:
the backend keeps only ciphertext, and only your approved devices read them. The agent that Dosi
runs on, Claude Code, Codex, or Copilot CLI, gets Dosi's instructions and memory with each conversation, as it
gets your messages.

Mobile push notifications travel through Apple's APNs or Google's FCM. Those providers see the IDs
of sessions that are waiting, finished, or failed along with their agent type and state, never
session names or contents.

Encryption does not hide this metadata or protect against server outages. Removing a device cuts
off access from that point on; if a device is lost or stolen, also generate a new recovery key to
keep that device out. If someone starts a fresh identity on your account while you still have
active devices, the backend delays it by 24 hours and notifies your existing devices so you can
cancel it. GitHub and Gitea credentials stay on your machine.

To report a reply or picture, hold it or right-click it and choose **Report…**. In project chat use
the message menu. For a sketch, use the sketch picker. The signed-in app shows the server that
receives the report. Its operator can read your account ID, the target and what you enter. Only the
text you choose to add is included. No files are attached. Reports expire after 30 days or earlier
when the relevant account is deleted.

Deleting your account removes its devices, recovery data, friend list, active shares, and owned
projects. Your messages in other people’s projects are deleted. Shared tasks and repository links
stay. Devices refresh when they reconnect. Exported copies and signed membership history, including
device names, can remain. The backend retains the deleted sign-in's issuer and subject for 30 days
to reject previously issued tokens.

## Verify a download

Every release includes `SHA256SUMS` (the SHA-256 digest of each artifact) and `SHA256SUMS.asc`,
signed with the same Kodosi key that signs the apt repository. Place both files next to your
download and run:

```sh
curl -fsSLO https://updates.kodosi.com/apt/kodosi-archive-keyring.pgp
gpgv --keyring ./kodosi-archive-keyring.pgp SHA256SUMS.asc SHA256SUMS
shasum -a 256 --ignore-missing -c SHA256SUMS
```

`gpgv` (from GnuPG) must report a good signature from key
`E8007A36D199B6EE755B1EE9C612C00442E52299`, and `shasum` must output `OK` for your file.

## Report a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/johnkozaris/Kodosi/security/advisories/new)
or email [security@kodosi.com](mailto:security@kodosi.com) with the commit or version, reproduction
steps, impact, and redacted logs. Please keep vulnerability details out of public issues.
