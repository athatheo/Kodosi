---
name: Kodosi for macOS
description: A warm workbench for people, agents and sessions, lit from the top left.
colors:
  ground: "#110E0C"
  ground-light: "#F0E9DC"
  surface: "#181411"
  surface-light: "#F7F2E8"
  raised: "#251D19"
  raised-light: "#FEFBF5"
  lifted: "#2E241F"
  lifted-light: "#FFFDF9"
  well: "#0C0A08"
  well-light: "#E8E0D2"
  terminal: "#0D0B09"
  terminal-light: "#FAF6EE"
  band: "#221A16"
  band-light: "#F1EADF"
  hairline: "#3B2F29"
  hairline-light: "#D9CCBA"
  ink: "#F1E9E3"
  ink-light: "#25160E"
  inkMuted: "#B3A094"
  inkMuted-light: "#5F4838"
  inkFaint: "#988578"
  inkFaint-light: "#7C6556"
  accent: "#DB8A62"
  accent-light: "#B05320"
  accentSoft: "#3E281C"
  accentSoft-light: "#F4DEC8"
  onAccent: "#160E0A"
  onAccent-light: "#FFFAF3"
  glowAmber: "#F2BC55"
  glowOrange: "#F08A4B"
  ready: "#7DBB99"
  ready-light: "#2F7D54"
  caution: "#DDB866"
  caution-light: "#8A6A1C"
  danger: "#E77A75"
  danger-light: "#B23A32"
typography:
  large: {fontFamily: "system-ui", fontSize: "28pt", fontWeight: 600, letterSpacing: "-0.6pt"}
  title: {fontFamily: "system-ui", fontSize: "20pt", fontWeight: 600, letterSpacing: "-0.4pt"}
  headline: {fontFamily: "system-ui", fontSize: "15pt", fontWeight: 600}
  subhead: {fontFamily: "system-ui", fontSize: "13pt", fontWeight: 600}
  callout: {fontFamily: "system-ui", fontSize: "14pt"}
  body: {fontFamily: "system-ui", fontSize: "13pt"}
  footnote: {fontFamily: "system-ui", fontSize: "12pt"}
  caption: {fontFamily: "system-ui", fontSize: "11pt", fontWeight: 500}
  mono: {fontFamily: "ui-monospace", fontSize: "12pt"}
rounded: {xs: "6pt", sm: "8pt", md: "10pt", lg: "14pt", xl: "18pt", sheet: "22pt", tile: "12pt"}
spacing: {sidebar: "252pt", dosi: "420pt", rail: "78pt", frame-inset: "8pt", header: "54pt", page: "36pt"}
motion:
  spring: {stiffness: 420, damping: 34, mass: 0.9}
  soft: {stiffness: 260, damping: 30}
  snappy: {stiffness: 620, damping: 40}
  select: "snappy at 1.45x speed"
  fade: "200ms cubic-bezier(0.23, 1, 0.32, 1)"
  hover: "120ms ease"
components:
  button-primary: {backgroundColor: "{colors.accent}", textColor: "{colors.onAccent}", rounded: "{rounded.md}", height: "32pt"}
  button-secondary: {backgroundColor: "{colors.lifted}", textColor: "{colors.ink}", rounded: "{rounded.md}", height: "32pt"}
  button-tinted: {backgroundColor: "{colors.accentSoft}", textColor: "{colors.accent}", rounded: "{rounded.md}"}
  input: {backgroundColor: "{colors.well}", textColor: "{colors.ink}", rounded: "{rounded.md}", height: "34pt"}
  segmented-track: {backgroundColor: "{colors.well}", rounded: "capsule", padding: "3pt"}
  segmented-thumb: {backgroundColor: "{colors.raised}", rounded: "capsule"}
  terminal-tile: {backgroundColor: "{colors.terminal}", rounded: "{rounded.tile}"}
---
# Design System: Kodosi for macOS

## Overview

The interface is a warm workbench lit from the top left. The sidebar sits on the base ground, a
single inset frame holds the active workspace, raised controls sit above the surface, and text
inputs sink into recessed wells. The copper cursor is the sole brand motif: it marks the
placeholder slot for a new session. Screens lead with the actual objects of work, keeping copy
minimal.

## Colors

Copper (`accent`) signals primary actions or active selection and nothing else. `glowAmber` briefly
flashes behind freshly updated items, while `glowOrange` is the dot for active work or off-screen
activity. Green (`ready`) indicates completion or verification and is never assigned
as a user avatar color.

Base tokens are dark mode; `-light` tokens are their light-mode counterparts. Always reference
`AppTheme` semantic roles rather than hardcoded hex values. All surfaces use solid fills. A
terminal adopts its host computer's light or dark appearance for everyone viewing it, and chrome
belonging to its session follows the same theme.

## Typography

Use `AppTextStyle` roles consistently: `large` for page titles, `title` for sheets, `headline` for
object names, `body` for chat messages and list rows, `footnote` and `caption` for metadata, and
`mono` for code and paths. Use sentence case for all labels. The wordmark is rendered as an image
asset.

A person picks the app font in Settings: the system font, or Kodosi NF, the Kodosi font, whose
letters come from the wordmark. It sets the text styles and the other words of the app in five
weights, from Regular to the Heavy of the wordmark. Monospaced text, terminals, and the menus and
alerts that the system draws keep their own fonts.

A person picks the text size in Settings: Small, Normal, Large or Larger, about one point a step at the size of the conversation. It scales the text styles, the other sizes of words and of the symbols beside them (`font(scaled:)`), and the heights of the controls that hold words, so a key keeps its text centered. Marks, avatars, pictures, icon-only keys and spacing keep their size. The terminal has its own font size, and a document on the canvas its own zoom.

## Layout

The window has no standard title bar. The sidebar collapses to an icon rail or widens for Dosi,
one inset frame holds the workspace, and settings/detail pages use a single centered column. When
chrome resizes or tiles appear and disappear, terminals snap straight to their final grid
dimensions without intermediate resizes.

## Elevation and depth

UI sits on three planes: resting, lifted (hover states, focused composers, popovers), and floating
(sheets, alerts, Go to). Raised elements carry a light top-left rim, a dark bottom-right rim, and
two subtle downward-right shadows; recessed wells carry an inner shadow.

Sheets rise centered over a dimmed window and popovers anchor to their trigger. Clicking outside
or pressing Escape dismisses either, unless the sheet requires an explicit decision.

The window of Notes has one quiet row at its top, with the window's buttons, the title Notes in its
middle, and the pin, which reads On top in copper while it keeps the window above other windows.
Inside, a collapsible sidebar on `surface` separates Notes and Calendar via top tabs, pairing a
wide New note key and category picker with on-demand search and footer filters beside the paper.
Everything else floats over the paper as a light card with a hairline and a soft shadow, with icons
drawn in lines: the keys at the top, which recede while you type, the pens in a slim rail beside the
page, the formatting bar, and the bar to ask an agent. The folded bar names the agent beside a
small Kodosi mark. The keys over selected text are for formatting and copying. The open
note in the list, the menus and the blocks of a page are cards of the same kind. Copper fills only
the key that acts, and a soft tint marks what is chosen. In a narrow window the page keeps the full
width and the list slides in over it.

## Shapes

Tags and pills are capsules, buttons are rounded rectangles, agents, projects, and icon tiles are
squircles, and people are circles. Empty fillable slots use a dashed outline.

## Components

### Icons and avatars
Icons are the [Kodosi icons](../assets/icons/README.md): each concept has the icon and the form that their
README gives it, and people's initials are set in Kodosi NF SemiBold. Agents use a squircle in the provider's color with its
glyph, and each helper an agent started shows as a small squircle in that color before the status
indicator while the helper works. People are circles colored from their identifier (your own avatar
is copper). Projects use a squircle of four colored tiles derived deterministically from the project
ID. Files appear as a dog-eared sheet tinted by file type.

### Status indicators
Every list row, card, tab, and tile header ends with a single status indicator, and it is the only
place a waiting state is shown: copper when waiting for input, a green check when done, and a
`caution` triangle when failed. While a program is working, a warm light orbits the edge of its
icon without any outer glow. A copper dot marks unread updates out of view. A dot can stay for
hours, so it moves for a moment at most when it comes, and then stands still.

### Buttons and selection
Buttons are flat rounded rectangles lit from the top left: copper for primary actions and subtle
neutral fills for secondary ones. Icon-only buttons turn copper only when toggled on and show a
tooltip after a brief hover delay. The sidebar's New key shows its shortcut only under the pointer.
At the sidebar's foot your avatar opens your account and a wide Menu key opens your places and
Kodosi's own items. Signed out, Sign in takes the width and Menu keeps its word beside it, because
that is when a person knows the app least. Menu shrinks to its icon only while a longer prompt needs
the row: a sign-in under way, or this computer waiting for approval.

Selected rows use a raised pill with a copper indicator bar. Segmented controls and tabs animate a
sliding raised thumb inside a recessed track. A switch between the sections of a page names every
section; where the page is too narrow for that, only the chosen section keeps its name.

### Settings
Settings has eight sections with the same names in the same order on every desktop: General,
Terminal, Agents, Dosi, Browser, Documents, Account, Shortcuts. They stand in one slim line under
the title, each with its picture beside its word, so that a person reads the names instead of
hovering over pictures. The line is no taller than any other switch: a taller bar outweighed the
settings it led to. Where the line does not fit, the bar takes two rows.

A setting has the same coloured tile and name wherever it appears. The tile helps people find a
familiar setting at a glance. People, agents, accounts and devices keep their own marks. A short
note sits below the name when needed, with the control at the end of the row.

### Questions that let someone in
A question that lets someone new in is a warning: a floating panel with a `caution` squircle that
holds a shield, the asker in `caution` when it was not you, a recessed row to tick whom you trust,
and a `danger` button that works only once that row is ticked and its draining countdown ring is
empty.

### Session tiles and launcher
Sessions render inside rounded tiles matching their host's theme. Header controls stay subdued
until hovered or selected, and the focused tile gets a thin copper border. The chat view occupies
the same tile body. The header shows where the session runs as a single plain line of text rather
than badges or form fields. Dosi's keys on a header never shorten their labels: as the header
narrows, the activity line shortens and then gives way, then the keys become one Answer key, and
then Dosi's face alone. The launcher is styled as the session about to open, using this Mac's
theme. Its agents come first, then a hairline, then Terminal. Agents that are not on the computer
fold away behind a key that says what it holds: "+2" while two are folded, an arrow back when they
show. The only × of the launcher closes it.

Settings and Friends take the window, and give it back: Escape, or the key that opened the page,
returns to the sessions or the project that were in front. Escape goes first to whatever is open
on the page, a list or a field being written in.

### Canvas and drag-and-drop
A session and its open canvas form two lobes of one body, with a soft waist at the seam between
them. The session name and view switch stay on the left lobe while the canvas toggle, the actions
menu, and the session close key stay anchored at the trailing edge without shifting as the canvas
opens, widens, or closes. Keys of a session you are not working in rest at 60%.

The canvas's switch says what the canvas holds and leads to each: Files with its count, Browser, and
Screen where the computer can show one. It sits in a recessed well. It leads the open canvas's
header and carries its words while there is room, then only the chosen one does; beside a closed
canvas it stands in its short form before the canvas toggle. An empty section is fainter until
selected. When Files is empty, the page offers Add a file to open the picker.
Where the canvas covers the session, the session's mark and name lead the header. Giving the canvas the session's room is a row of the actions menu,
not a key, because people rarely change it; a double click on the seam and a click on the small
session do the same. Dosi's canvas has the same header without a session's keys.

When enabled, Code follows Screen in the switch. Show the folder tree and Git review in
one collapsible sidebar with two tabs. Folder and document icons are ink in both tabs, and
the Git letter beside a name carries the color. Nest changed files under their folders and
show the parent connections beside the commits. Open a commit in place to see its files
without losing the graph. Up to 620 points wide the code has the whole page and the sidebar
opens over it, with whole names.
Use one row for the current file, navigation, Find and Changes. Changes turns a
file's diff on and off in the same place and is raised while the diff shows. The code has
the rest of the height. A file that can be written is the editor itself: a click puts the
caret there, no key starts or ends editing, and no box marks the line of the caret. Use copper corners to point out a requested range without replacing
a selection. A location offered while the person edits or selects says so in one line above
the code, with Show and a close mark, and leaves a dot on Code. A line with several choices
puts them below its sentence.

The pencil before the canvas toggle marks up either a file or the browser. A dot means marks are waiting.
While the marks are open, the key is raised and copper like the chosen part of the switch. While they
are closed, a dot on it says that some wait. The marks cover only the thing that they are about, so
the tabs, the address and the bar of a document stay. They show once their picture is there. When
they go, the thing below already stands at the same line, so nothing jumps. One bar at the foot has
everything to press, as in a note.

Files and browser tabs sit above their content. Browser tabs keep their place while the browser
starts or recovers, so the address bar stays still. Someone who opens the browser names its first page
next, so the address takes the keyboard at once and keeps what they enter until the browser runs. A
question that a page asks after Back, Forward, Reload or a tab's close key takes the keyboard too and
gives it back, so the next key never reaches a chat or a terminal. Escape says no. File tabs run from the last file shown to the
first, so a new file arrives at the end. A tab shows its close key while it is chosen or under the
pointer, and the key takes a press on 24 points. Closing the shown tab shows the tab that takes its
place, or else the one before it, so a person stays in Files. One plus follows the last tab: it adds
a file, or opens a browser tab. The three keys of a page (ad blocking, sound, sign-ins) stand
together after the address. A question about a page starts at the words: selecting them raises a
lifted capsule above them with the agent's mark and "Ask … about this". A whole file is asked about
from its tab's menu, so the header has no key for it. Drop targets show a dashed copper outline while
the dragged item appears as a lifted chip.
A session dragged within its list in the sidebar leaves a dashed slot where it would land, and the
other rows move aside for it.

The shared browser and a computer's screen show one state on their picture, calm by default: the
picture alone while live; the last picture dimmed with a `glowOrange` dot while it comes
back, which turns into a Reconnecting pill if that takes a while; one line under an icon in a well
when the computer is away; and Try again only when something broke unexpectedly. A spinner without
words appears only while waiting for a first picture, and a green check says Copied for a moment.
A covered window keeps the last browser picture, or says Viewing paused if none has arrived.
A click on a dimmed picture does nothing, because it could hit something that is no longer there.
What is typed into a page still arrives, unless such a click came first.
A screen that takes no input has one `caution` line between its bar and its picture.

The browser and native windows use the same copper arrow. Open corners mark the target without
covering its label. A click lands at the tip, then the arrow moves aside to reveal the result.
The Takeover command uses the window icon. The copper K lives in the active bar, where it
responds to speech and shows the working light while a command is being resolved.

### Conversation and Dosi
Your own messages align right as bubbles; other people show an avatar and name, and agents show
their icon, owner, and session name. Mentions render as tinted chips.

A session's chat composer is one object. One quiet key groups the provider’s model name,
effort, permission mode and chevron. Usage sits alongside it. The words have a tall area of their own
above the keys. A press anywhere in it writes, so a hand that aims at the text does not open the model.
The waveform for Record meeting sits beside the plus. A meeting belongs to
the conversation that hears it, so a session shown as a terminal has no such key and the menu bar
starts one there. While it records the key is copper and stops it. A bar without room gives words
up one at a time, starting with the mode's name, the words of
the usage readings, a long model name, then the numbers. A picture or file of the next message that still gets ready shows a
spinner in its place, and Send waits for it. The opening of a new turn stays within reach while its
reply grows. The latest answer has its copy and quote keys underneath; older keys yield to the
words until the pointer or keyboard reaches them. A stopped or failed turn keeps its status in
sight. No key of a message covers its words.

Tasks, helpers, queued messages and suggestions use only the height they need. Long lists and
questions scroll within their panels. In a short tile the dock can scroll too, so the newest
reply and the composer stay within reach. An answered question gives way to a waiting line
until the agent confirms it. A smaller viewport is not a request to stop following the reply.

Dosi shows one waiting message with its cancel key. Several share a single count so they
don't crowd out the conversation. Open the count to review or cancel them in sending order.

A picture in the conversation keeps its room from its size before it comes, on a quiet well, and
fades in; one that the chat cannot show keeps the sign of a picture there. A message shows one
picture whole, the upper part of a very long one, and several as square tiles. Under the folded
steps, two small thumbnails and a count of any others let you open what the agent saw without losing
your place. An opened step shows its pictures in a row of one height. The pictures that the agent
made stand on their own under its words, with what they show as a quiet caption. A picture opens
over the dimmed window and rises as a sheet does, and sharpens in place once the whole picture
comes, with its caption under it. Its keys sit on raised capsules: closing and keeping it at the
top, and going through the chat's pictures at its sides, with a quiet count of where it is, only
while the chat has more than one.

The chat mic shows voice levels, Cancel and Done. The words appear above these controls,
faint where the recognizer may still change them. Send returns when the mic stops.

Active work uses a copper spinner and matching semibold label. Keep the label and still ring when
motion is reduced. Completed steps return to the quieter text style.

A file result in either chat uses the [copper K artwork](../../docs/brand/kodosi-mark.png) beside
the filename, not a typeset initial.

Dosi's avatar is the Dosi icon come alive: its head, the wordmark's rounded o, in the dark with two
copper eyes, sitting directly at the bottom of the sidebar without a container box. Its face and a
single monospace status line report activity; nothing pops up unprompted.

## Motion

Show activity where the person is looking. In the sidebar, a light orbits a working session's
icon. In the conversation, light passes through the words of the current action or the live
Thinking label. The letters stay in place, with no extra symbol or motion on the turn header.
Finished text and the wordmark stay still. Keyboard navigation through lists updates immediately
without lag. When reduced motion is enabled (in macOS
or Kodosi Settings) or when the window is hidden, transitions become instant and looping animations
stop. Low Power Mode stops the loops but keeps feedback for individual actions.

- Terminals take their new size and place in the frame of a change while the canvas waist settles
  around the seam; single and grid views, a dropped tile, and a note under a terminal switch in one
  frame.
- A segmented control and a section's tabs move only their thumb. What the choice changes, such as
  the layout of the stage, shows at once.
- A chat keeps earlier turns in place. Sending from earlier in the thread goes straight to the
  new turn when it starts; a message waiting for a busy agent stays beside the composer.
- A page or live document keeps its placeholder until it can draw beneath it, then the placeholder
  fades away. An already drawn document returns without a fade. Reopening HTML reuses the file
  bytes, not the running page. A cached picture shows as soon as its pixels are ready.
- The sidebar and the rail show whole: their parts never fade in one after another.

## Guidelines

Do:

- Use the spring curves defined in `AppTheme.Motion`, and only animate in response to user actions
  or real state transitions.
- Maintain full keyboard focus, accessibility labels, stable accessibility identifiers, localized
  strings, and selectable message text.
- Leave the keyboard with the box that a person writes in. A session that connects, answers or opens by
  itself never takes it, only one that the person picks does. A sheet gives it back to the box that had it.
- Keep what a person types after they picked a session until that session has the keyboard, for two seconds
  at most. A click or a shortcut ends the wait, and nothing of it reaches another session. A click in a
  tile decides itself what there gets the keyboard, so it holds keys only for a session that is not ready.
- Pause hidden terminal surfaces, and run looping animations in Core Animation rather than SwiftUI
  timers.

Don't:

- Clip or scale the terminal surface; always inset it cleanly inside its tile.
- Add outer glows, blurs, colored shadows, gradients, gloss, or bright rims to icons, cursors, or
  buttons, or use copper decoratively.
- Add explanatory copy where an object, status indicator, or single short label is already clear.
