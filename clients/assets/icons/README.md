# Kodosi icons

Every Kodosi app draws its icons from the files in `svg/`, so each icon has one shape on every
platform. Each file is one icon as filled outlines on a 24-point grid:

- `<name>.svg` is the line form, for actions, states and menus.
- `<name>.fill.svg` is the solid form, for what is selected, such as a place or a section, and for
  small filled marks in a row, such as a status sign or a pinned folder.
- `place.<name>.svg` is a place's key in the phone bars.

The icons follow the Kodosi logo: pieces with flat ends, a hairline gap where a diagonal piece
crosses another, containers drawn as the wordmark's rounded o instead of circles, square dots, and
the copper cursor block as the live part of an icon. What floats over a page of Notes is the
exception: its tools are drawn in lines, larger and lighter, in
[signs.ts](../../../libs/notes/views/kit/src/signs.ts).

Change an icon here, then run each app's `generate-icons.py` and `python3 clients/assets/icons/generate-notes.py`
to refresh the native and Notes copies. CI checks them against the originals. Notes takes the marks
of the agents from the Mac and iPhone app in the same way. The [fonts](../fonts/README.md) carry the
icons too.

## What each icon means

Each concept has one icon. Every app shows that icon for it. No icon stands for two concepts,
except that the marks inside a file's icon reuse other drawings to name the file's kind. The table
lists concepts; an icon that only one settings row or one screen shows is left to the code. An icon
is in its line form unless the table says otherwise. "Solid when selected" means the solid form
marks the place, section or choice in view. A mark in a row is a small solid icon beside words,
such as a status sign.

### Places

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Sessions | `sessions` | solid when selected; bar key `place.sessions` | All your sessions |
| Projects | `projects` | solid when selected; bar key `place.projects` | Your projects, and one project |
| Dosi | `dosi` | solid when selected; bar key `place.dosi` | Dosi, also while it works on a step |
| Machines | `machines` | solid when selected; bar key `place.machines` | Your computers, and a computer whose system Kodosi does not know |
| Notes | `notes` | solid when selected; bar key `place.notes` | Your notebook |
| Settings | `settings` | solid when selected; bar key `place.settings` | Settings |
| Menu | `app-menu` | | The sidebar's menu |
| More | `more` | bar key `place.more` | More actions, and the bar's More |
| Friends | `friends` | solid when selected | Your friends, and working with them |

### Sessions

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Session | `terminal` | solid when selected | A session and its terminal view |
| Chat | `chat` | solid when selected | A session's chat view, and Dosi's chat |
| Session actions | `menu` | | The menu that adjusts a session and its agent |
| Command line | `prompt` | | A shell with no agent, or a command that ran |
| New | `add` | | Makes a new one, or adds one more |
| Decrease | `remove` | | Takes one away from a number |
| Close | `close` | | Closes or removes something, clears, or declines |
| Minimize | `minimize` | | Puts a session tile or the window out of the way while it runs |
| Maximize and restore | `maximize`, `restore` | | The window buttons that fill the screen with the window and return it to its size |
| Fill the space | `expand` | | Gives a session, the canvas or a terminal all the room |
| Back to size | `shrink` | | Returns it to its size |
| Grid and single | `grid`, `single` | solid when selected | All open sessions as tiles, or one at a time |
| Sidebar | `sidebar` | | Shows or hides the sidebar |
| Details | `info` | | Details of a session or a project |
| Edit | `edit` | | Changes a name or a file, or marks what the canvas shows; the Edits mode |
| Write | `compose` | | Writes a new message, chat or file |
| Share | `share` | | Shares with other people |
| Shared | `shared` | mark in a row | Something that people share, and with whom |
| Stop | `stop` | solid | Stops what runs now |
| Leave | `leave` | | Leaves a project or a shared session, or signs out |
| Unread and read | `app-badge`, `answered` | | Marks something unread, or read |
| Pin | `pin` | mark in a row when pinned | Pins a session |
| Folder | `folder` | mark in a row for a folder of sessions | A folder |
| Offline | `offline` | | A computer or a session that does not answer |
| Not available | `bolt-off` | | A session that ended or is gone |
| Phone or tablet | `phone` | | A phone or a tablet |
| Remote host | `server` | | A session on another host over SSH |
| Container or VM | `container` | | A session in a container or a virtual machine |
| Root | `hash` | | A session whose shell runs as root |
| Keyboard | `keyboard`, `hide-keyboard` | | Shows or hides the keyboard; typing into a session |
| Arrows and Return | `arrow-up`, `arrow-down`, `arrow-left`, `arrow-right`, `return` | | The arrow keys and Return; up and down also move to earlier or later items |
| Shortcuts | `command` | | Keyboard shortcuts and the keys that they press |

### Chat and agents

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Send | `send` | | Sends a message |
| Talk | `mic` | | Talks instead of typing |
| Listen to a call or meeting | `listen` | | Dosi writes down a call or a meeting on the Mac |
| Picture | `picture` | | A picture |
| Mention | `at` | | Mentions a person, a session or an agent |
| Hand over | `turn` | | Hands an agent's work to this chat's agent |
| Copy | `copy` | | Copies |
| Paste | `paste` | | Pastes |
| Select text | `focus` | | Selects part of a message |
| Read aloud | `speaker` | | Reads a message aloud |
| Agent | `agent` | | An agent, its model and its instructions |
| Ask from a note | `about.fill` | the logo itself where the screen has colors | The bar that asks an agent about a note |
| Agents | `agents` | | Several agents: the helpers that an agent started, or the agents on a computer |
| Ask | `ask` | mark in a row while it waits | A question: the Ask mode, an agent's question, waiting for your answer |
| Auto | `wand` | | The Auto mode |
| Unrestricted | `unrestricted` | | The Unrestricted mode |
| Plan and tasks | `tasks` | | A plan or a list of tasks, and the Plan mode |
| Locked | `lock` | mark in a row beside words | Locked, private or encrypted; the Rules mode |
| Permissions | `shield-check` | | What an agent or Kodosi may do, and the approval of this device |
| Fast mode | `bolt` | solid while on | Fast mode |
| Effort | `gauge` | | How hard the model thinks |
| Context window | `chip` | | How much the model reads |
| Verbosity | `lines` | | How much of its work an agent shows |
| Use | `cost` | | What the agent's plan has used |
| In the background | `sync` | | Work that runs in the background |
| Recap | `text-append` | | The agent's recap of earlier work |
| Waiting | `clock` | | Something that waits its turn |
| Tool | `tools` | | A tool or a skill that the agent used |
| Start | `play` | | Starts or resumes |
| Seeing | `eye` | | Looks at something, or sees you |
| Showed | `windows` | | Dosi showed something on a canvas |
| Posted | `chats` | solid when selected | A project's chat |
| Resume | `history` | | Earlier conversations and pages |

### Canvas, files and the web

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Canvas | `canvas` | | Shows or hides the canvas |
| Files | `stack` | solid when selected | The files on the canvas |
| Browser | `browser-a` | solid when selected | The shared browser |
| Ad blocking | `shield`, `shield-off` | solid when selected | Blocks ads and trackers in the shared browser |
| Screen | `display` | solid when selected | A computer's screen, and one of its displays |
| Window | `window` | | One window |
| Web page | `web` | | A web page |
| Link | `link` | | A link |
| Open | `open` | | Opens in its app or in the browser |
| Add a file | `doc-add` | | Adds a file to the canvas |
| Ask about this | `message-agent` | | Asks the session's agent about this |
| Save a copy | `save` | | Saves a copy |
| Trash | `trash` | | Deletes, or moves to the Trash |
| Clear | `erase` | | Clears a chat |
| Search | `search` | | Searches, and goes to what it finds |
| File | `doc` | | A file |
| Page | `doc-rich` | | A page on the canvas |
| Document | `live-doc` | | A live document and its viewer |
| Sheet and presentation | `sheet`, `presentation` | | A spreadsheet or a presentation, and its viewer |
| Text | `align` | | Plain text: a text file and its viewer |
| Sharing off | `eye-off` | | A computer that does not share its screen |
| Recording | `recording` | | Screen recording |

### Projects and tasks

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Repository | `repository` | solid when selected | A Git repository |
| Issue | `issue` | | An issue |
| Completed | `done` | mark in a row when done | Completes something; something that is done or chosen |
| Not completed | `circle` | mark in a row for the step under way | Something that is not done yet |
| Empty | `empty` | | Nobody or nothing |
| Pick up | `hand` | | Picks up a task; a task in progress |
| Release and reopen | `undo`, `reopen` | | Puts a task back; reopens it |
| Task note | `quote` | | The note that closed a task |
| List item | `checkbox`, `checked` | `checked` solid | An item of a checklist, open or done |
| Branch | `branch` | | A branch |
| No connection | `no-connection` | | A project that cannot connect |

### People and devices

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Person | `person` | mark in an avatar's place | A person: you, a friend, an account |
| Add a person | `person-add` | | Adds a friend, or invites people |
| Remove a person | `person-remove` | | Removes a friend or a member |
| Verified | `verified` | mark in a row | A verified identity, and verifying one |
| Identity changed | `exclaim` | | A friend's identity changed |
| Lets someone in | `shield-warning` | solid | A change that lets someone new in |
| Block and report | `block`, `flag` | | Blocks or reports a person or a message |
| Codes | `qr`, `scan` | | Shows a code, or scans one |
| Computer | `computer-mac`, `computer-windows`, `computer-linux` | | A computer by the system that it runs |
| Devices | `pair` | | Your devices, a device that is not a known computer, and adding one |
| Remove a device | `minus-circle` | | Removes a device |
| Keys | `key` | mark in a row while it waits | Signs in; a key or a sign-in |
| Asleep | `asleep` | | A computer asleep |
| Stay awake | `awake` | | Stays awake |
| Wake | `alarm` | | Wakes a computer from sleep |

### Settings and status

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Appearance | `appearance` | | Light, dark or automatic |
| Light and dark | `sun`, `moon` | solid when selected | Light or dark |
| Notifications | `bell` | | Notifications |
| Updates | `download` | | An update of Kodosi |
| Quit | `power` | | Quits Kodosi |
| Kodosi | `about` | | Kodosi itself, and its version |
| Done | `check` | mark in a row as a status sign | Done, yes, selected, copied, saved |
| Failed | `warning` | mark in a row as a status sign | Failed, or a warning |
| Needs your approval | `wave` | mark in a row | Waits for your approval |
| Try again | `refresh` | | Refreshes, reloads, tries again |
| Back | `chevron-left` | | Goes back |
| Into | `chevron-right` | | Goes forward or into a page; parts a computer from its folder |
| Expand | `disclosure` | | Shows or hides what is under it, and turns while open |
| Choices | `chevron-down`, `chevrons` | | Opens a menu of choices; picks one of a few values |
| Filter | `filter` | | Filters a list |
