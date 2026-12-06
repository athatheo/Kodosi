# Kodosi for macOS

Native Swift app embedding the Rust runtime and Ghostty.

## Build and run

In addition to the [shared toolchains](../../docs/DEVELOPMENT.md#toolchains), you need an Apple
silicon Mac running macOS 26.6+, Xcode 27.2+, and the pinned Rust toolchain. The first build
downloads the pinned SwiftLint, SwiftFormat, and XcodeGen versions (defined in
[Tools.env](../apple/Tools.env)) into `clients/apple/.tools/`.

```sh
clients/macos/scripts/build.sh
```

Then open and run the `KodosiDesktop` scheme in Xcode. Debug builds connect to a
[local backend](../../docs/DEVELOPMENT.md#local-backend--isolated-validation) at `127.0.0.1:5180` and authenticate
against the disposable Keycloak from `server/sign-in/keycloak.sh` at `localhost:8284` (override via
`KODOSI__AUTH__ISSUER`). Run `clients/macos/scripts/build.sh release` to build against the
production service.

Run `clients/macos/scripts/lint.sh` for Swift formatting, SwiftLint, and icons, `swift test --package-path clients/apple`, `swift test --package-path clients/macos`, and `swift test --package-path clients/macos/Listen` for host-less unit tests, and `clients/macos/scripts/build.sh --check-strings` to verify the app build and string catalogs.

## CLI integration

The app binary also acts as the `kodosi` CLI, sharing the app's Keychain identity. Installing the
app into `/Applications` symlinks `~/.local/bin/kodosi` automatically (the Homebrew cask creates
its own link), and shells inside Kodosi always find it on `PATH`. For a local build from source:

```sh
ln -s /absolute/path/Kodosi.app/Contents/MacOS/Kodosi ~/.local/bin/kodosi
```

## Releases

Release builds auto-update via [Sparkle](https://sparkle-project.org), configured with the feed
URL and public key in `Config/Release.xcconfig`. Run `clients/macos/scripts/release/package.sh`
to build the notarized DMG, `clients/macos/scripts/release/generate-cask.sh` to update the Homebrew cask, and
`clients/macos/scripts/release/generate-appcast.sh` to generate the signed Sparkle appcast.

`scripts/release/make-dmg.py` draws the DMG's window from Kodosi's colors and arrow icon, gives
the disk the app's icon, and writes the window's layout without Finder, so packaging opens no
window and needs no one at the Mac. Packaging needs `uv` to install the script's pinned libraries.
