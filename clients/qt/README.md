# Kodosi for Linux and Windows

Native Qt desktop app embedding the Rust runtime and Ghostty's VT engine. Build each platform
natively on that OS.

## Linux

Requires Linux x86-64 (Ubuntu 24.04 recommended), GCC 14+, the pinned Rust toolchain, `uv`,
an active desktop D-Bus session, and these system packages:

```sh
sudo apt-get install build-essential g++-14 git curl unzip zstd pkg-config \
  libgl1-mesa-dev libegl1-mesa-dev libxkbcommon-dev libfontconfig1-dev \
  libglib2.0-dev libdbus-1-3 dbus-x11 libxcb-cursor0 libxkbcommon-x11-0 \
  libnss3 libasound2t64 libgbm1 libxcb-dri3-0 libxcomposite1 libxdamage1 \
  libxrandr2 libxtst6 libxkbfile1 libwayland-dev libxext-dev libva-dev libpulse0 \
  libpipewire-0.3-dev libclang-dev libxi-dev libxtst-dev
export CC=gcc-14 CXX=g++-14
cd clients/qt && ./scripts/build/install-tools.sh && .tools/cmake/bin/cmake --preset dev && .tools/cmake/bin/cmake --build --preset dev
./build/dev/src/kodosi-qt
```

The first build downloads pinned Qt (with Qt WebEngine), CMake, Ninja, and Python tools into
`clients/qt/.tools/`, which a Linux worktree links to the main checkout's, and compiles Kodosi
Screen, the native window worker and the pinned `agent-browser` binary next to the app.

`clients/qt/scripts/build/lint-linux.sh` runs pin, license, icon, QML, and translation checks; `clients/qt/scripts/build/check-linux.sh` builds and runs CTest. `clients/qt/scripts/release/package-linux-release.sh` builds
the Debian, Arch, and portable packages into `build/release/` (requires `patchelf`, `dpkg-deb`,
`binutils`, `zstd`, `desktop-file-utils`, and `appstream`). The `.deb` package targets glibc 2.39+
and configures the Kodosi apt repository so OS updates update Kodosi too.

## Windows

Requires Windows 11 24H2+. Run scripts from Git Bash with Visual Studio 2022+ (including the
"Desktop development with C++" workload and "C++ Clang Compiler for Windows"), Rust via `rustup`,
`uv` (`uv python install 3.12 --default`), and [NASM](https://www.nasm.us). Keep the
repository checkout path under roughly 90 characters to avoid Windows path-length limits.

```sh
clients/qt/scripts/build/check-windows.sh
```

Run `clients/qt/scripts/release/package-windows-release.sh` to output `build/release/kodosi-<version>-windows-<arch>.msix`. Install an unsigned test build from
an elevated PowerShell prompt:

```powershell
Add-AppxPackage -Path build\release\kodosi-<version>-windows-x64.msix -AllowUnsigned
```

The MSIX package puts `kodosi` on `PATH`, registers the `kodosi://` URL handler, stores data in
`%USERPROFILE%\.kodosi`, and pulls updates from its
[App Installer file](packaging/windows/Kodosi.appinstaller.in). Because Windows only applies MSIX
updates at launch, a running instance downloads the update and restarts to apply it once nothing
would be lost, or when you choose to restart. The repo
currently ships prebuilt Ghostty binaries for x64 only (built via the Windows Ghostty library
workflow), so Windows builds target x64 only.

### Microsoft Store

Set the Partner Center identity in `KODOSI_STORE_NAME`, `KODOSI_STORE_PUBLISHER` and
`KODOSI_STORE_PUBLISHER_DISPLAY_NAME`. Use a new increasing `KODOSI_STORE_VERSION` of
the form `Major.Minor.Build.0` with a nonzero major number. Run
`clients/qt/scripts/release/package-windows-release.sh --store` from Git Bash.
The resulting x64 MSIX goes to `clients/qt/build/store/` for Partner Center to sign.
The Store handles its updates. Direct downloads keep the original identity and App Installer feed.
Test each channel with a disposable profile before moving an existing installation.

## CLI

Release packages install `kodosi` alongside `kodosi-qt`. In a development checkout, run
`cargo build --manifest-path runtime/Cargo.toml --locked --bin kodosi` to produce `./runtime/target/debug/kodosi`. Third-party notices live in
[packaging/licenses](packaging/licenses/) (shared Rust license overrides live in [scripts/licenses](../../scripts/licenses/)).
