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
  plain `Text`, `TextEdit` or `TextArea` sets it.
- People's initials in avatars are set in Kodosi NF. A letter that the font does not have comes
  from the system's font.
- Motion uses short eased transitions in place of macOS springs. Looping indicators tick from a
  single shared clock (matching Android) and run at a lower frame rate when software rendering is
  active.
- On Linux, the window manager draws native window decorations. On Windows, Kodosi renders a
  custom title bar and window controls.
- A dragged item carries no lifted chip, so a session dragged within its list in the sidebar stays
  faintly visible in the slot where it would land.
