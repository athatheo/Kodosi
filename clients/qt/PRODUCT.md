# Kodosi for Linux and Windows

See [PRODUCT.md](../../docs/PRODUCT.md) for shared product decisions and [DESIGN.md](DESIGN.md) for
the visual system.

The Qt desktop app mirrors the [macOS app](../macos/PRODUCT.md) in layout and behavior. Every
control is keyboard-accessible, works with screen readers, and shows visible focus indicators.

## Platform differences

- The Qt app does not record meetings or offer speech settings, dictation or Read aloud.
  A phone can still use Soniox when talking with Dosi on a Linux or Windows computer.
- Plain `Ctrl` keystrokes always pass through to programs inside the terminal, so app shortcuts
  use `Ctrl+Shift` paired with the corresponding macOS shortcut key.
- In a session's chat or Dosi, `Ctrl+Shift+F` finds words in the focused conversation. A message's context
  menu quotes it in a reply or uses it as a new draft when the composer is empty.
  When Dosi offers session names after `@`, Tab inserts the selected name without sending.
- Updates are handled natively by the system package manager on Linux and App Installer on
  Windows.
- HTML pages, live document editors, and Notes only load when Chromium's sandbox is available.
  In environments that block the sandbox (such as running as root on Linux), canvas files fall
  back to cards that let you open the file externally or save a copy, and the app doesn't offer
  Notes.
- The window of Notes has the system's title bar on Linux, where the window manager's own menu
  keeps a window above the others. On Windows, Kodosi draws that title bar and gives it the pin.
- The app shows another computer's screen on the canvas of that computer's sessions, as the Mac
  app does. Settings offer to share this computer's own screen only where the system lets Kodosi
  capture a display of the account; a desktop that Kodosi starts on a virtual screen needs no
  setting.
- The app reads no WebP pictures, so a WebP picture in a chat shows only as large as its small copy,
  also when it opens, and its viewer neither copies nor saves it.
