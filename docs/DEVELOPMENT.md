# Development

See [AGENTS.md](../AGENTS.md) for the repository layout and [Architecture](ARCHITECTURE.md) for
how the subsystems connect.

## Toolchains

Install `just`, Python 3.12+, and the toolchains for the areas you work on. Keep all tools and
dependencies local to the repository:

- Rust is pinned in [rust-toolchain.toml](../rust-toolchain.toml). Run `just rust-tools-install`
  to install `cargo-deny` and `cargo-machete` into `.tools/rust/`.
- .NET is pinned in [backend/global.json](../backend/global.json); place that SDK in
  `backend/.tools/dotnet/`.
- Bun is pinned in [.bun-version](../.bun-version) and is required for the document views, the
  notes view, and sign-in. The recipes and app builds install it into `.tools/bun/` when they need
  it.
- The sign-in Keycloak extension builds with Maven inside Docker, caching downloads in
  `.tools/maven/`.
- Linked Git worktrees use the main checkout's tools, where Bun, the Cargo tools, the Apple tools
  and agent-browser keep each pinned version in a folder of its own, while each worktree keeps its
  own build output, so removing a worktree removes its builds. To share compiled Rust dependencies
  between worktrees, set Cargo's `build.rustc-wrapper` to
  [sccache](https://github.com/mozilla/sccache) in your user Cargo configuration.
  `just prune-caches --dry-run` lists what deleted worktrees and old pins left behind.
- Native client prerequisites live in the [macOS](../clients/macos/README.md),
  [Linux and Windows](../clients/qt/README.md), [iOS](../clients/ios/README.md), and
  [Android](../clients/android/README.md) READMEs. On Windows, run `just` recipes in Git Bash.

Cargo, Bun and NuGet enforce a minimum publish-age cooldown on new package releases (configured in
[.cargo/config.toml](../.cargo/config.toml), each `bunfig.toml` and
[backend/NuGet.Config](../backend/NuGet.Config)) so compromised releases are caught before Kodosi
picks them up. To take an urgent fix immediately, run the Cargo, Bun or .NET command:

```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
bun add --minimum-release-age=0 <package>@<version>
dotnet package update <package>@<version> --project backend/Kodosi.slnx
```

## Commands

Run from the repository root (`just --list` shows every available recipe):

| Command | Purpose |
| --- | --- |
| `just check` | Run the checks that cover the files your branch changed |
| `just rust-cli-build` | Build the dev `kodosi` CLI |
| `just agent-browser-build` | Build the pinned `agent-browser` binary next to the dev CLI |
| `just documents-check` | Build, lint, and test document views and Rust crates |
| `just documents-app-check` | Format-check and lint the standalone Tauri documents app |
| `just documents-app-run <files>` | Launch the standalone documents app with one window per file |
| `just notes-check` | Build, lint, and test the notes view and Rust crate |
| `just browser-check` | Format-check, lint, and test the shared browser crate and engine |
| `just stream-check` | Format-check, lint, and test the stream crates and encoders |
| `just screen-check` | Format-check, lint, and test the screen crates and the Kodosi Screen helper |
| `just browser-engine-build` | Build Kodosi Browser for development into `.tools/kodosi-browser/` |
| `just rust-check` | Run the Rust formatting, Clippy, dependency, Ghostty, and test checks |
| `just rust-viewer-test` | Lint and test the viewer build; pull requests run it for you |
| `just backend-check` | Verify the .NET SDK pin, build, and run backend tests (DB tests require Docker) |
| `just check-all` | Run Rust, documents, notes, browser, stream, screen, backend, and translation checks |
| `just mac-build`, `just mac-check` | Build or check the macOS app |
| `just mac-release-build`, `just ios-device-build` | Build the Release macOS app or the Release iOS app for devices, as a release does |
| `just linux-build`, `just linux-check` | Build or fully check the Linux app |
| `just windows-check` | Build and check the Windows app |
| `just windows-rust-lint` | Cross-lint the Windows Rust runtime in Docker from any host |
| `just ios-build`, `just ios-check` | Build or check the iOS app |
| `just android-build`, `just android-check` | Build or fully check the Android app |
| `just sign-in-check` | Lint and build the sign-in theme, and build and test its Keycloak extension (requires Docker) |
| `just translations-check` | Verify every user-facing string is translated across all languages |
| `just prune-caches` | Remove the Xcode builds of deleted worktrees and the tools of old pins |

Run `gitleaks git` manually to scan Git history for leaked secrets (reviewed false positives live
in [.gitleaksignore](../.gitleaksignore)). Release packaging recipes live in each client's own
`justfile`.

## Before a pull request

Run `just check`. It runs the checks that cover the files your branch changed, one after another;
`just check --list` only names them. The checks that pull requests repeat take their files from the
workflows in `.github/workflows/`, and the app checks, which run only on a developer's computer,
take theirs from `scripts/check.py`. A change of Rust code that only another system compiles (`cfg`)
adds the check that compiles it for that system. For the runtime, that is `just windows-rust-lint`,
which needs Docker, `just ios-rust-lint` or `just android-rust-lint`, and on macOS and Linux, which
have no such lint, the check of that system's desktop app. For Kodosi Screen and its encoders, it is
the check of that system's desktop app, which alone builds them there.

Each check waits for its turn: one check runs at a time in the worktrees of a checkout, because
checks that run together slow each other and fail tests that have time limits.

`just check` leaves two cases to you:

- A change of what a release builds and packs (Xcode project settings, build phases and their
  scripts, bundled tools, notices, the Ghostty library), or of Swift code that only a Release or a
  device build compiles (`#if DEBUG`, `#if targetEnvironment(simulator)`): run
  `just mac-release-build` and `just ios-device-build`. For a change of the Android app's R8 keep
  rules, of the code that they keep for the JNI bridge, or of its Gradle setup, run
  `just android-release-build`, then install the app on a phone and use it, because what R8 removes
  fails only when it runs. `just check` names these builds for the files that it knows.
- Linux or Windows app code on a computer with another system. Name once a computer of that system
  that you reach over SSH (into Git Bash on Windows) and that can
  [build the app](../clients/qt/README.md), and a folder there that only this check uses:

  ```sh
  git config kodosi.linux-check <user>@<computer>:<folder>
  git config kodosi.windows-check <user>@<computer>:<folder>
  ```

  The branch's scripts and tests run there as that user, so make it an account of its own, without
  release or signing access. `just linux-check` or `just windows-check`, and so `just check`, then
  copies the working tree to that folder with `rsync`, which both computers need and Git for Windows
  lacks, deletes there what left the working tree, and runs the check there. With no such computer,
  `just check` names the check that it cannot run. Trigger the `Linux app` or `Windows app` workflow
  manually against your branch and wait for it to pass:

  ```sh
  gh workflow run "Linux app" --ref <branch>
  ```

Pull request CI repeats the checks of its workflows and does not build client apps. It also runs
`just rust-viewer-test`, whose tests repeat those of the full build without the host, so
`just check` leaves it out. Nightly builds on `main` build the Linux app, Windows app, and
Windows package.

## Run the backend

Set `ConnectionStrings__Kodosi` and the OIDC settings from [Self-hosting](SELF-HOSTING.md), then
run `just backend-run` (which runs database migrations before starting; back up existing data
first).

To spin up a local backend at `127.0.0.1:5180` authenticating against `auth.kodosi.com`, create a
named PostgreSQL volume for [compose.yaml](../compose.yaml):

```sh
docker volume create kodosi-dev-postgres
export KODOSI_POSTGRES_VOLUME=kodosi-dev-postgres
just backend-docker-run
```

`just backend-docker-stop` stops the containers while preserving the volume. Upgrading to a new
major PostgreSQL version in `compose.yaml` requires a new volume (the old volume stays untouched).
To use a different identity provider, such as the disposable Keycloak started by
`sign-in/keycloak.sh`, override `Auth__Authority` and `Auth__Audience` in a local Compose override
and copy the account-deletion client credentials printed by `sign-in/keycloak.sh` into the
`Auth__AccountDeletion` settings described in [Self-hosting](SELF-HOSTING.md).

Debug builds of the macOS, iOS, and Android apps automatically target `127.0.0.1:5180` and the
disposable Keycloak from `sign-in/keycloak.sh` (overridable via `KODOSI__AUTH__ISSUER`). For the
Qt app and CLI, set `KODOSI__BACKEND__API=http://127.0.0.1:5180` (and `KODOSI__AUTH__ISSUER` if
using another issuer).

## Contracts and Ghostty

Run `just protocol-gen` to regenerate `protocol/desktop-runtime.json` from the Rust definitions;
Rust tests verify it stays in sync. After changing the C FFI in `kodosi-ffi-c`, copy the generated
header from the build output to `clients/apple/Sources/KodosiKit/kodosi_runtime.h`. Run
`just ghostty-check` to verify Ghostty pins, digests, and notices; see
[terminal/ghostty/PROVENANCE.md](../terminal/ghostty/PROVENANCE.md) for upgrade steps. To try
uncommitted native dependencies, such as a rebuilt Ghostty that `Ghostty.lock` does not pin yet, run
`just working-tree-build` in `clients/macos`: it archives the Mac app with the Release settings from
the working tree and marks it as one that cannot be published, where `just mac-release-build`
builds only committed sources against `Ghostty.lock`, as a release does.

[AgentBrowser.lock](../AgentBrowser.lock) pins the `agent-browser` version and Git commit bundled
alongside the `kodosi` binary. App builds compile it into `.tools/agent-browser/` using its own
`Cargo.lock`. When updating the pin, verify the release tag, update both fields, rebuild each app,
and re-run `just agent-browser-build` (`just rust-cli-build` does not rebuild it).

### Kodosi Browser engine

Kodosi Browser links against prebuilt CEF pinned by `cef-dll-sys` (downloaded and verified at build
time, so Chromium is never compiled from source):

- `browser/build/build-engine.py --output-dir <folder>` builds the engine using `uv` and writes its
  archive and feed metadata.
- `scripts/generate-engine-feed.py <folder>` aggregates all platform archives into the signed feed
  (reading the signing key from stdin) hosted on the update site.
- In development, set `KODOSI_BROWSER_ENGINE` to the built engine binary to bypass the update feed.
  After changing code under `browser/`, re-run `just browser-engine-build` because no other recipe
  rebuilds it.
- Host and engine must agree on `VERSION` in `browser/crate/src/link.rs`. Feed URLs and engine
  builds are keyed by that protocol version, so hosts only fetch and connect to compatible engines,
  allowing app and engine releases to ship independently. Bump `VERSION` whenever the link protocol
  changes, and bump `browser/engine/Cargo.toml` on every engine change so hosts recognize the
  newer build in the feed.

### Kodosi Screen

Kodosi Screen, the helper that captures a computer's screen and plays viewers' input there, ships
with each desktop app, which builds it with `screen/build/build-helper.py`:

- On a Mac it is an app of its own inside the Mac app's `Contents/Helpers`, where the Mac build
  puts it and signs it, so that macOS grants Screen Recording and Accessibility to it alone. The
  host starts it through Launch Services, so it needs its own permissions in System Settings even
  when the terminal that starts the host has them.
- On Linux and Windows it is the `kodosi-screen` program next to the `kodosi` program, where the
  app's build puts it, optimized even in a development build because it may encode video in
  software. The host runs it as its child. On Linux it shares the screen through the desktop's
  portal (remote desktop and screen cast, with the clipboard where the desktop offers it), PipeWire
  and libei, so it needs a desktop whose portal offers remote desktop with libei input, such as KDE
  Plasma 6. On X11 it uses the X server's shared memory, DAMAGE, XFIXES, XTEST and RandR instead.
  Building it needs PipeWire's headers and libclang (`libpipewire-0.3-dev` and `libclang-dev` on
  Ubuntu), also for `just screen-check`.

A host that does not run from an app, such as `just rust-cli-build`, finds the helper through
`KODOSI_SCREEN_HELPER`: the helper's `Kodosi.app` folder on a Mac, the program elsewhere.

## Texts and languages

Write every new user-facing string in English in code, then translate it into German, Greek,
Spanish, French, Italian, Japanese, Korean, and Simplified Chinese:

- Swift: `Text("…")` and `String(localized: "…")` (passing `bundle: .module` in shared packages).
  After building macOS or iOS, run `just apple-strings-sync` to extract new keys into the String
  Catalogs.
- Qt: `qsTr()` in QML and `tr()` in C++, using `%n` for plurals. Run `just linux-strings-sync` to
  update `clients/qt/i18n/`.
- Android: `stringResource(R.string.…)` in Compose, with entries in every
  `clients/android/app/src/main/res/values*/strings.xml`.
- Runtime: `text!("… {name} …", name = value)` for user-facing messages, with translations in
  `runtime/texts/`. Internal fault details stay English via `Text::plain`.
- Backend: user-facing rejection messages stay English in C# and are mapped to localized templates
  in `backend_refusals()` inside `runtime/src/network/http.rs` (with translations in
  `runtime/texts/`).
- Document views: `say("…")` from `@documents/words`, with translations in
  `documents/views/words/src/`.
- Notes view: `say("…")` from `@notes/words`, with translations in `notes/views/words/src/`.
- Sign-in theme: `sign-in/src/login/i18n.ts`, `sign-in/src/account/words.ts`, and
  `sign-in/src/email/messages/`.

`just translations-check` flags missing translations or mismatched format placeholders.
`just mac-check`, `just ios-check`, and `just linux-check` also fail if String Catalogs or Qt `.ts`
files are missing strings from the source.

## Isolated validation

Always test against real boundaries using a disposable database and a disposable
`KODOSI_DATA_ROOT`. Also set `KODOSI_PRODUCTION_DATA_ROOT` to your real data root so the runtime
refuses to overlap with production data. Use `KODOSI__RUNTIME__INITIAL_SHELL` to choose the shell
for new sessions.

On macOS, the app gives its host `<KODOSI_DATA_ROOT>/harness-home` as `HOME`. On other platforms,
terminals inherit your real `HOME`, so point `KODOSI__RUNTIME__INITIAL_SHELL` at a wrapper script
that sets a disposable `HOME`. On Linux, a host spawned by CLI commands inherits the systemd user
session environment (with your real `HOME`) and reads agent config directories for plan usage; run
it with a disposable `HOME` and a bogus `DBUS_SESSION_BUS_ADDRESS`. Never touch real provider
settings, memory, conversations, credentials, or working files.

The app and the host write redacted `app.log` and `host.log` files into the data root; inspect them
for sensitive data before attaching them to issues. Setting `KODOSI_TERMINAL_DEBUG=1` makes the
macOS and iOS apps log terminal view sizing and lifecycle events to stderr.

Agent chat adapters live in `runtime/links/` (and `kodosi acp` for Antigravity CLI). After
changing an adapter or upgrading an agent CLI, test the real agent inside an isolated host and
verify its chat view in the app. For Claude Code, run `claude plugin validate` against the generated
plugin in the data root. Chat replay fixtures come from real agent conversations; record fresh ones
with the agent and scrub private paths before committing.

## Data formats

See [AGENTS.md](../AGENTS.md) for when saved formats can change without backward compatibility.
Database changes always need a new migration (`dotnet ef migrations add <Name>` inside
`backend/`). Any breaking protocol change must bump the minimum supported version in `protocol/`
in the same change.
