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
