# Kodosi for Linux and Windows: design

The Qt app implements the [macOS design system](../macos/DESIGN.md): colors, typography, layout,
elevation, shapes, components, and interaction rules.

- Always use `KodosiTheme` semantic roles instead of raw color values. Anything belonging to a
  session derives its roles from that session's `Look`; the launcher uses the local computer's
  theme.
- Text, icons next to text, and controls that contain text get their sizes from the theme's font
  roles, `controlHeight`, `fieldHeight`, or `scaled()`, so they follow the chosen text size as they
  do on macOS.
- Icons are the [Kodosi icons](../assets/icons/README.md): each concept has the icon and the form that
  their README gives it, drawn as filled outlines in one color: ink at rest, copper for a selection. The app draws
  them from a generated copy of the outlines that its code names.
- Text takes its family from the theme's `fontFamily`, the app font of Settings, because a Qt
  Quick text keeps the family that it starts with. Kodosi's text controls take it themselves; a
  plain `Text` or `TextEdit` sets it.
- `Controls/` has one of each, such as `Question` before something happens, `RenameField`, `TabStrip`,
  `SheetHead`, and `KTextArea` and `LineInput` to write in. `Surfaces/` has what things are made of and
  how they move, such as `Raised`, `Well`, and `Capsule` for a few words above other things. `Signs/`
  has the marks of people, projects, agents and states. `Composer/` has the box for a message,
  `Prose/` an agent's words, and `Agents/` an agent's account, use and effort. What only one part of
  the app shows is in the folder of that part.
- Every thread is a `ThreadView`: it stays at its end until someone reads further up, and keeps their
  place.
- What nobody has seen yet is not made, because every row and tile would carry it otherwise. A sheet, a
  question or a menu is a `Later`, the menu of a key a `KeyPopup`, a page or a panel that stays a `Shown`,
  and a layer that comes and goes with the pointer a `Fade`.
- People's initials in avatars are set in Kodosi NF. A letter that the font does not have comes
  from the system's font.
- Motion uses short eased transitions in place of macOS springs. Looping indicators tick from a
  single shared clock (matching Android) and run at a lower frame rate when software rendering is
  active. Keep long-lived dots static. Each animation frame redraws the window.
- On Linux, the window manager draws native window decorations. On Windows, Kodosi renders a
  custom title bar and window controls.
- A dragged item carries no lifted chip, so a session dragged within its list in the sidebar stays
  faintly visible in the slot where it would land.
