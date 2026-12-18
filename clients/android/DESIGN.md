# Kodosi for Android: design

The Android app adapts the [macOS design system](../macos/DESIGN.md) to native Android navigation
and ergonomics:

- Colors match the macOS light and dark palettes edge to edge behind system bars (dynamic
  wallpaper colors are not used). Material surfaces adopt Kodosi color and text roles without
  tonal elevation tinting. System-bar icon contrast follows the app's active theme even when it
  differs from the OS theme, while preserving Android's navigation bar contrast handling.
- UI text uses the app font of Settings, the system font or Kodosi NF, at the
  [iOS type scale](../ios/DESIGN.md) in `sp` so it honors user font scaling. Touch targets are at
  least 48 dp.
- Screens use shared Kodosi components throughout: raised cards, solid-bezel buttons with pressed
  states, and recessed fields with copper focus rings. Standard buttons and fields use a 13 dp
  corner radius (matching iOS) instead of Material capsules. User avatars are circles, and project
  and agent icons match across all platforms.
- Icons are the [Kodosi icons](../assets/icons/README.md): each concept has the icon and the form that
  their README gives it, drawn as fills in one color. The bar and the rail show the place keys. People's initials are
  capitals in Kodosi NF, and a letter that it does not have shows in the system font.
- Terminals sit inside a rounded tile matching their host computer's light or dark theme
  regardless of the app's theme, using JetBrains Mono at 12 dp on phones and 14 dp on tablets
  (scaled by the terminal font setting rather than system font scale). Accessory keys above the
  keyboard render as small raised caps in the terminal's theme. A session's chat follows the app's
  theme. The session header places its controls below the name when they do not fit beside it.
- The first prompt stays beside Start or just above it while agent settings load. In chat,
  **Latest** has its own space below the messages. With a landscape keyboard, the composer
  puts the draft and Send on one row; file previews and warnings scroll separately above them.
- The places (**Sessions**, **Projects**, **Dosi**, **Machines**, and **Settings**) maintain
  independent back stacks via Navigation3 with predictive back. **Friends** lives under Settings
  with a pending-request count. Navigation sits on the base ground with copper active icons (no
  Material pill indicator): a compact bar shows icons alone, and a wide rail names each place. A
  compact bar's last key stays lit while a place from its page is in view; a place opens from that
  page and returns to it as a pushed page does. While a page scrolls down, the compact bar shrinks
  to one raised round key, and the icon of the place in view moves into it. Compact layouts hide
  bottom navigation inside project detail; wide layouts switch to a navigation rail with a key for
  each place and put project chat alongside tasks, repositories, or sessions.
- Animations follow the system animator scale, and looping indicators stay still inside decorative
  illustrations and in battery-saver mode. Section selectors use a recessed track with a sliding
  raised thumb showing only the active label. Message composers lift on focus and keep their send
  button inside the field. The chat composer shows the files of the next message above the words,
  pictures as thumbnails and other files as tiles with their icon and name, each with a small raised
  remove key, and a spinner in the place of a file that still gets ready, which Send waits for. The
  chat's pictures show as thumbnails that keep their room in a quiet fill while they come: above the
  words of their message, as small squares in the queue, and in a row in an opened tool step. Under
  the folded steps, two small thumbnails and a count of any others let you open what the agent saw
  without losing your place. Pictures the agent shows you have a larger row of their own, with the
  agent's words under them. A picture that does not come keeps a tile with a picture glyph, and a
  message shows a tile with a file glyph and the name for each of its other files. A picture opens
  large on a raised card over the app's ground, which covers the chat and fades as a drag down
  takes the picture away.
- On an e-paper display the app draws for the panel rather than for glass: every animation ends at
  once, as with the system's Remove animations, and nothing ripples, stretches, or breathes. Colors
  turn to paper and ink, with grays the panel shows without dithering and text dark enough for its
  fast black-and-white modes. Surfaces are flat, with outlines in place of shadows, bevels,
  gradients, and scrims, and floating ones such as dialogs and menus carry a heavier ink outline.
  Buttons change fill or outline on press without shrinking. The compact bar stays open while
  a page scrolls. Terminals follow the app's light or dark rather
  than the host computer's, and their colors are mapped so text stays dark and backgrounds stay
  light, with reverse video and selections as solid ink. Automatic appearance means light, since a
  dark page ghosts more.
- Notes uses a full-screen Browse and Editor stack with bottom thumb bars on phones (filling the
  screen behind the system bars) and a collapsible `Notes | Calendar` sidebar beside the writing
  canvas on tablets and wide windows. A pen's toolbox is a collapsible raised pill with Pen,
  Fineliner, Marker, Shapes, Eraser, Lasso, quick presets, and paper templates; on e-paper it sits
  flat with high-contrast outlines and zero shadows or transitions. E-paper tablets have larger
  controls and text throughout the app, including dialogs. On a pen tablet the title and category
  sit in the top bar, the presets show ink samples, and the sidebar opens over the paper without
  resizing the handwriting. The keyboard key fills while the formatting bar takes the place of
  the pen tools. Pen and Fineliner leave the live line on the BOOX panel. Marker refreshes the
  highlighted area as soon as the page has blended it. Erasing refreshes the sweep and any marks
  it removed.
- Sign-in, file picking/saving, notification preferences, and biometric prompts delegate to native
  Android system UI. Error states show their explanation and recovery action inline.
- Talking in a chat replaces the composer with a talk bar: bars that rise with your voice beside
  what talking does, a stop key with a copper square in the place of the mic, and Send in its own
  place, whose ring fills during the pause that sends. Words that did not go out yet wait above it
  as your message.
- Dosi's composer shows Dosi's face, which looks at you while you type. A talk with Dosi replaces
  the composer with a talk bar: Dosi's face, bars that rise with your voice while
  you can speak, the words of the one who speaks, and a stop key with a copper square. While the
  talk goes on, the system's call notification shows Dosi's face in copper, its turn in one word,
  and the time, with the system's own key that ends the call.
- Desktop-only controls are omitted.
