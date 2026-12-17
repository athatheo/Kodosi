# Kodosi for iPhone and iPad: design

The iOS app shares the [macOS visual system](../macos/DESIGN.md) adapted to native iOS
navigation:

- Text scales with Dynamic Type, and all touch targets are at least 44 pt.
- Navigation uses the tab bar of the system on iPhone, with icons alone, which shrinks to the icon
  of the place in view while a page scrolls, and switches to a sidebar on iPad; navigation stacks
  use large titles, sheets use detents, and lists support swipe actions and context menus.
- Terminals sit inside a rounded tile matching their host computer's light or dark theme, rendered
  in JetBrains Mono at a user-selected font size in Settings (independent of Dynamic Type). The
  accessory key row above the keyboard adopts the terminal's theme, while the chat view follows
  the app's appearance.
- Accessory keys divide the available width evenly without scrolling. When one row would shrink
  a key below 44 pt, the arrows move to a second row so the keys stay easy to hit.
- In landscape on iPhone, actions and suggestions sit beside the draft so the keyboard leaves
  room for two lines. Longer drafts scroll inside the field. A first prompt keeps its line
  breaks; only Start launches the agent.
- Haptics fire when one of your sessions starts waiting or finishes, and when you send a message.
- Talking in a chat replaces the composer with a talk bar: bars that rise with your voice beside
  what talking does, a stop key with a copper square in the place of the mic, and Send in its own
  place, whose ring fills during the pause that sends. Words that did not go out yet wait above it
  as your message.
- A talk with Dosi replaces Dosi's composer with a talk bar: Dosi's face, bars that rise with your
  voice while you can speak, the words of the one who speaks, and a stop key with a copper square.
  The Lock Screen and the Dynamic Island show a talk on Kodosi's ground: Dosi's face in copper, the
  time that the talk lasts, and the stop key. Nothing but the time changes there.
- A picture of the chat opens over the whole screen on the app's ground, with its close key and
  Share at the top and, among several pictures, a quiet count of where it is between them. It
  follows the finger to the next picture, and down, where the ground fades to show the chat and a
  long enough swipe closes it.
- Notes uses a full-screen Browse and Editor stack with thumb-zone bottom bars on iPhone (in its
  tab bar place or a sheet), and a collapsible `Notes | Calendar` sidebar beside the writing canvas
  and collapsible stylus pill on iPad.
- Desktop-only controls are omitted rather than shown disabled.
