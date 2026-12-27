# Kodosi for iPhone and iPad: design

The iOS app shares the [macOS visual system](../macos/DESIGN.md) adapted to native iOS
navigation:

- Text scales with Dynamic Type, and all touch targets are at least 44 pt.
- Navigation uses the tab bar of the system on iPhone, with icons alone, and switches to a sidebar on
  iPad; navigation stacks use large titles, sheets use detents, and lists support swipe actions and
  context menus. The bar keeps its size while a page scrolls, because a list that is scrolled to its
  end can hang the app with bars that collapse.
- Terminals sit inside a rounded tile matching their host computer's light or dark theme, rendered
  in JetBrains Mono at a user-selected font size in Settings (independent of Dynamic Type). The
  accessory key row above the keyboard adopts the terminal's theme, while the chat view follows
  the app's appearance.
- On iPhone, the bar over a session gives its name all the room that the keys leave, and no key moves
  when somebody comes. Who else is here stands below the name, before the place, which leaves out its
  folder and then its computer when they do not fit. Beside the canvas key, the changes are in the menu.
- Terminal keys stay on one row without scrolling. The small raised caps have touch targets at
  least 44 pt across. Control C, the arrows and Hide keyboard stay in reach. More holds Write a
  message and any other keys that don't fit.
- What an agent just showed on a canvas that is not in view appears as itself: the file's sheet and
  its name on one lifted capsule under the canvas key. The capsule is the key that opens it, so it
  has no Open key and no close key; a swipe sends it away, and it goes back into the canvas key by
  itself, which keeps a dot.
- Mark up has its key in the bar of the canvas, on iPhone as an icon. The key stays there while the
  marks are open, because it also puts them away. When you write about them, only their own bar rises
  above the keyboard, and the picture keeps its place.
- With the keyboard up in landscape, the canvas leaves its bars out, so a text, the marks and a page
  in the browser get all the room. The header of the browser and of a screen stays, because its key
  puts the keyboard away.
- In chat, tasks, helpers and queued messages take only the space they need above the composer.
  Long lists scroll in place, with a shorter limit while a question needs an answer. Long
  questions scroll too and leave room for the draft. The keyboard stays when a question comes, so
  nothing slides under typing fingers. In landscape it leaves an empty box, because the question
  needs its room, and stays for a message that has words, with a key that shows the question. An
  answered question gives way to a waiting line until the agent confirms the answer. The chat follows new replies unless the
  reader scrolls back or searches; Latest returns to the end.
- In landscape on iPhone, actions and suggestions sit beside the draft so the keyboard leaves
  room for two lines. Longer drafts scroll inside the field. A first prompt keeps its line
  breaks; only Start launches the agent.
- With a hardware keyboard, what a person types while a session opens waits for it, as on the Mac.
- Haptics fire when one of your sessions starts waiting or finishes, and when you send a message.
- The chat mic shows a live level, Cancel and Done. While listening, show the draft above
  these controls and dim provisional words. Send returns when the mic stops.
- Active work uses a copper spinner and matching semibold label. Keep the label and still ring when
  motion is reduced. Completed steps return to the quieter text style.
- A talk with Dosi replaces Dosi's composer with a talk bar: Dosi's face, bars that rise with your
  voice while you can speak, the words of the one who speaks, and a stop key with a copper square.
  The Lock Screen and the Dynamic Island show a talk on Kodosi's ground: Dosi's face in copper, the
  time that the talk lasts, and the stop key. Nothing but the time changes there.
- A picture of the chat opens over the whole screen on the app's ground, with its close key and
  Share at the top and, among several pictures, a quiet count of where it is between them. It
  follows the finger to the next picture, and down, where the ground fades to show the chat and a
  long enough swipe closes it.
- Notes gives the page all the room it has, in its tab bar place or a sheet. The title, the pens and
  the K bar float over the paper as light cards with a hairline and a soft shadow, and the
  `Notes | Calendar` list slides in over the page. The pens are a slim rail beside the page, on
  iPhone a row under the title. The folded bar shows a small K and the agent's name. Where the
  keyboard leaves little room, formatting keys take its place until you select text to ask about.
- Desktop-only controls are omitted rather than shown disabled.
