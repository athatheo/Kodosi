# Kodosi for Linux and Windows: design

The Qt app implements the [macOS design system](../macos/DESIGN.md): colors, typography, layout,
elevation, shapes, components, and interaction rules.

- Always use `KodosiTheme` semantic roles instead of raw color values. Anything belonging to a
  session derives its roles from that session's `Look`; the launcher uses the local computer's
  theme.
- Text, icons next to text, and controls that contain text get their sizes from the theme's font
  roles, `controlHeight`, `fieldHeight`, or `scaled()`, so they follow the chosen text size as they
  do on macOS.
- Icons are the [Kodosi icons](../icons/README.md), drawn as filled outlines in one color: ink at
  rest, copper for a selection. A selection and a small filled mark, such as a pinned folder, show
  the solid form. The app draws them from a generated copy of the shared outlines.
- People's initials in avatars are set in Kodosi NF. A letter that the font does not have comes
  from the system's font.
- Motion uses short eased transitions in place of macOS springs. Looping indicators tick from a
  single shared clock (matching Android) and run at a lower frame rate when software rendering is
  active.
- On Linux, the window manager draws native window decorations. On Windows, Kodosi renders a
  custom title bar and window controls.
- A dragged item carries no lifted chip, so a session dragged within its list in the sidebar stays
  faintly visible in the slot where it would land.
