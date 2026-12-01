# Kodosi icons

Every Kodosi app draws its icons from the files in `svg/`, so each icon has one shape on every
platform. Each file is one icon as filled outlines on a 24-point grid:

- `<name>.svg` is the line form, for actions, states and menus.
- `<name>.fill.svg` is the solid form, for what is selected, such as a place or a section, and for
  small filled marks in a row, such as a status sign or a pinned folder.
- `place.<name>.svg` is a place's key in the phone bars.

The icons follow the Kodosi logo: pieces with flat ends, a hairline gap where a diagonal piece
crosses another, containers drawn as the wordmark's rounded o instead of circles, square dots, and
the copper cursor block as the live part of an icon.

Change an icon here, then run each app's `generate-icons.py` to write that app's copy again. The
Mac, iPhone, Android and Linux checks fail while a copy differs. The [fonts](../fonts/README.md)
carry the icons too.

## What each icon means

Each concept has one icon, and every app shows that icon for it. A row lists the cases of one
concept, and no icon stands for two concepts, except that the marks inside a file's icon reuse other
drawings to name the file's kind. An icon is in its line form unless the table says otherwise.
"Solid when selected" means the solid form marks the place, section or choice in view, and a mark in
a row is a small solid icon beside words, such as a status sign.

### Places

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Sessions | `sessions` | solid when selected; bar key `place.sessions` | The place with all your sessions |
| Projects | `projects` | solid when selected; bar key `place.projects` | Your projects, and one project |
| Dosi | `dosi` | solid when selected; bar key `place.dosi` | Dosi, also while it works on a step |
| My machines | `machines` | solid when selected; bar key `place.machines` | Your computers, and a computer whose system Kodosi does not know |
| My notes | `notes` | solid when selected; bar key `place.notes` | Your notebook |
| Settings | `settings` | solid when selected; bar key `place.settings` | Settings, the Settings and more menu, a chat's settings |
| More | `more` | bar key `place.more` | More actions of a project, a person or a message; the bar's More |
| Friends | `friends` | solid when selected | Your friends, and working with them |

### Sessions

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Session | `terminal` | solid when selected | A session and its terminal view |
| Chat | `chat` | solid when selected | A session's chat view, and Dosi's chat |
| Session actions | `menu` | | The menu that adjusts a session and its agent |
| Command line | `prompt` | | A shell with no agent, a command that ran, the `kodosi` command |
| New | `add` | | Makes a new session, project, task, tab or account; adds one more |
| Decrease | `remove` | | Takes one away from a number |
| Close | `close` | | Closes a sheet, a session, a tab or the window; removes an item from a list; clears; declines |
| Minimize | `minimize` | | Puts a session tile or the window out of the way while it runs |
| Maximize and restore | `maximize`, `restore` | | The window buttons that fill the screen with the window and return it to its size |
| Fill the space | `expand` | | Focuses a session, widens the canvas, fits the terminal to this screen |
| Back to size | `shrink` | | Returns to the tiles, the canvas side by side, the whole screen in view |
| Grid and single | `grid`, `single` | solid when selected | All open sessions as tiles, or one at a time |
| Sidebar | `sidebar` | | Shows or hides the sidebar |
| Details | `info` | | Details of a session or a project |
| Edit | `edit` | | Renames; the Edits mode; the agent changed a file |
| Write | `compose` | | Writes a message or starts a new chat; the agent wrote a file |
| Share | `share` | | Shares a session with friends or a project, your invite, or a picture |
| Shared | `shared` | mark in a row | A session that people share, and with whom |
| Stop | `stop` | solid | Stops the agent's turn, Dosi, talking or reading aloud |
| Leave | `leave` | | Leaves a project or a shared session, takes a session out of a project, signs out |
| Unread and read | `app-badge`, `answered` | | Marks a session or a project unread, or read |
| Pin | `pin` | mark in a row when pinned | Pins a session |
| Folder | `folder` | mark in a row for a folder of sessions | A folder: where a session runs, choosing one, showing a file in it |
| Offline | `offline` | | A computer or a session that does not answer |
| Not available | `bolt-off` | | A session that ended or is gone |
| Phone or tablet | `phone` | | A phone or a tablet |
| Remote host | `server` | | A session on another host over SSH |
| Container or VM | `container` | | A session in a container or a virtual machine |
| Root | `hash` | | A session whose shell runs as root |
| Keyboard | `keyboard`, `hide-keyboard` | | Shows or hides the keyboard; Dosi typed into a session |
| Keys | `arrow-up`, `arrow-down`, `arrow-left`, `arrow-right`, `return` | | The arrow keys and Return. Up also goes to earlier messages and the parent folder, down to later ones and to a drop |
| Shortcuts | `command` | | Keyboard shortcuts, keys that Dosi pressed, a command in Go to |

### Chat and agents

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Send | `send` | | Sends a message |
| Talk | `mic` | | Talks instead of typing |
| Picture | `picture` | | A picture, or adds one to the next message |
| Mention | `at` | | Mentions a person, a session or an agent |
| Hand over | `turn` | | Hands an agent's work to this chat's agent |
| Copy | `copy` | | Copies |
| Paste | `paste` | | Pastes |
| Select text | `focus` | | Selects part of a message |
| Read aloud | `speaker` | | Reads a message aloud |
| Agent | `agent` | | An agent, its model, and the instructions that bring one into a project |
| Agents | `agents` | | The Agents settings, the helpers that an agent started, the agents on a computer |
| Ask | `ask` | mark in a row while it waits | The Ask mode, a question of an agent, waiting for your answer |
| Auto | `wand` | | The Auto mode |
| Unrestricted | `unrestricted` | | The Unrestricted mode |
| Plan and tasks | `tasks` | | The Plan mode, an agent's plan, a project's tasks, making a task |
| Locked | `lock` | mark in a row beside words | Locked, private or encrypted; App lock; the Rules mode |
| Permissions | `shield-check` | | What an agent or Kodosi may do; approving a device |
| Fast mode | `bolt` | solid while on | Fast mode |
| Effort | `gauge` | | How hard the model thinks |
| Context window | `chip` | | How much the model reads |
| Verbosity | `filter`, `lines`, `align` | | Quiet, Standard and Detailed; `lines` also names Verbosity, `filter` filters a list, `align` is text |
| Use | `cost` | | What the agent's plan has used |
| In the background | `sync` | | Commands that run in the background |
| Recap | `text-append` | | The agent's recap of earlier work |
| Waiting | `clock` | | A message that waits for the agent; Dosi waited |
| Tool | `tools` | | The agent used a tool or a skill |
| Started | `play` | | Starts a session, or resumes a conversation in a new one |
| Looked | `eye` | | Dosi looked at a session; sites that see you across sites |
| Showed | `windows` | | Dosi showed something on a canvas |
| Posted | `chats` | solid when selected | A project's chat; Dosi posted in one |
| Resume | `history` | | Earlier conversations, and earlier pages of the browser |

### Canvas, files and the web

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Canvas | `canvas` | | Shows or hides the canvas |
| Files | `stack` | solid when selected | The files on the canvas |
| Browser | `browser-a` | solid when selected | The shared browser |
| Screen | `display` | solid when selected | A computer's screen on the canvas, and one of its displays |
| Window | `window` | | One window; Kodosi's own window |
| Web page | `web` | | A web page; the agent fetched one |
| Link | `link` | | A link: copies it, links a repository by its address |
| Open | `open` | | Opens in its app or in the browser |
| Add a file | `doc-add` | | Adds a file to the canvas |
| Ask about this | `message-agent` | | Asks the session's agent about this |
| Save a copy | `save` | | Saves a copy |
| Trash | `trash` | | Deletes, or moves to the Trash |
| Clear | `erase` | | Clears a chat |
| Searched | `search` | | Search and Go to; the agent searched |
| File | `doc` | | A file: one that the agent read, a PDF, the licenses |
| Page | `doc-rich` | | A page on the canvas |
| Document | `live-doc` | | A live document, its viewer, the Documents settings |
| Sheet and presentation | `sheet`, `presentation` | | A spreadsheet or a presentation, and its viewer |
| Text | `align` | | A title, a text file and its viewer |
| Pages | `pages` | | Shows a document as pages |
| Sharing off | `eye-off` | | A computer that does not share its screen |
| Recording | `recording` | | Screen recording and its permission |
| File marks | `code`, `braces`, `hash`, `outline`, `menu`, `diff`, `align` | inside a file's icon | HTML or XML, JSON, Markdown, YAML, TOML, a diff, text |

### Projects and tasks

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Repository | `repository` | solid when selected | A Git repository |
| Issue | `issue` | | An issue and its number; adds issues |
| Done | `done` | mark in a row when done | Completes a task; a task, an issue or an answer that is done or chosen |
| Not done | `circle` | mark in a row for the step under way | A task, a step or an answer that is not done |
| Empty | `empty` | | Nobody or nothing: up for grabs, no place on a key, a skipped question |
| Pick up | `hand` | | Picks up a task; a task in progress |
| Release and reopen | `undo`, `reopen` | | Puts a task back; reopens it |
| Task note | `quote` | | The note that closed a task |
| List item | `checkbox`, `checked` | `checked` solid | An item of a checklist in a message, open or done |
| Branch | `branch` | | A new branch, and where branch folders go |
| No connection | `no-connection` | | A project that cannot connect |

### People and devices

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Person | `person` | mark in an avatar's place | You, a friend, an account |
| Add a person | `person-add` | | Adds a friend, invites people to a project |
| Remove a person | `person-remove` | | Removes a friend or a member |
| Verified | `verified` | mark in a row | Verifies or trusts an identity; a verified friend |
| Identity changed | `exclaim` | | A friend's identity changed |
| Lets someone in | `shield-warning` | solid | A change that lets someone new in |
| Block and report | `block`, `flag` | | Blocks or reports a person or a message |
| Codes | `qr`, `scan` | | Shows your invite or a device's code; scans one |
| Computer | `computer-mac`, `computer-windows`, `computer-linux` | | A computer by the system that it runs |
| Devices | `pair` | | Your devices, a device that is not a known computer, and adding one |
| Remove a device | `minus-circle` | | Removes a device |
| Keys | `key` | mark in a row while it waits | Signs in; the recovery key; copied sign-ins; connecting GitHub |
| Asleep | `asleep` | | A computer asleep; never stays awake |
| Stay awake | `awake` | | Stays awake; keeps the screen on |
| Wake | `alarm` | | Wakes a computer from sleep |

### Settings and status

| Concept | Icon | Form | Meaning |
|---|---|---|---|
| Appearance | `appearance` | | Light, dark or automatic |
| Light and dark | `sun`, `moon` | solid when selected | Light and dark appearance, dark pages, dark terminals |
| Terminal text | `text-format`, `text-size`, `line-height`, `ibeam` | | Font, size, line height, cursor |
| Scrollback | `to-top` | | Lines kept for each terminal |
| Reduce motion | `wind` | | Reduce motion |
| Language | `language` | | Language |
| Notifications | `bell` | | Notifications |
| Updates | `download` | | Updates |
| Quit | `power` | | Quits Kodosi |
| Kodosi | `about` | | About Kodosi, its version, the Kodosi service |
| Legal and help | `shield-lock`, `doc-plain`, `support` | | Privacy policy; terms of use and Dosi's instructions; support |
| Permissions of the Mac | `accessibility`, `notify-ok`, `drive` | | Accessibility, App Management, Full Disk Access |
| Form predictions | `form` | | The browser fills in forms |
| Done | `check` | mark in a row as a status sign | Done, yes, selected, copied, saved |
| Failed | `warning` | mark in a row as a status sign | Failed, did not load, a warning |
| Needs your approval | `wave` | mark in a row | Waits for your approval |
| Try again | `refresh` | | Refreshes, reloads, tries again |
| Back | `chevron-left` | | Goes back, or to the previous picture |
| Into | `chevron-right` | | Goes forward, into a page or a submenu, or to the next picture; parts a computer from its folder |
| Expand | `disclosure` | | Shows or hides what is under it, and turns while open |
| Choices | `chevron-down`, `chevrons` | | Opens a menu of choices; picks one of a few values |
