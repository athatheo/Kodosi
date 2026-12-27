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
- **Find in chat** (`Ctrl+Shift+F`) finds words in Dosi's conversation while the keyboard is in
  Dosi's panel or no session is in front. Otherwise it searches the current session's chat. A
  message's context menu quotes it in a reply or uses it as a new draft when the composer is empty.
- When no dialog is open, Kodosi handles app shortcuts. Even if the command is unavailable,
  its shortcut stays out of the terminal. `Ctrl+K` and `Ctrl+,` also open
  **Go to** and Settings where no terminal has the keyboard.
  When Dosi offers session names after `@`, Tab inserts the selected name without sending.
- Updates are handled natively by the system package manager on Linux and App Installer on
  Windows.
- HTML pages, SVG drawings, live document editors, Code, Mark up, and Notes only load when Chromium's
  sandbox is available. In environments that block the sandbox (such as running as root on Linux),
  canvas files fall back to cards that let you open the file externally or save a copy. Code,
  Mark up and Notes are unavailable.
- The window of Notes has the system's title bar on Linux, where the window manager's own menu
  keeps a window above the others. On Windows, Kodosi draws that title bar and gives it the pin.
- The app shows another computer's screen on the canvas of that computer's sessions, as the Mac
  app does. Settings offer to share this computer's own screen only where the system lets Kodosi
  capture a display of the account; a desktop that Kodosi starts on a virtual screen needs no
  setting.
- Qt cannot decode WebP pictures. On the canvas, use the file card to open one or save a copy.
  Chat shows only the thumbnail, even in the viewer. The viewer cannot copy or save it.
