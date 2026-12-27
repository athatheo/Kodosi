# Development

See [AGENTS.md](../AGENTS.md) for contribution rules and [ARCHITECTURE.md](ARCHITECTURE.md) for how the parts fit together.

## Repository layout

| Where | What lives there |
|---|---|
| [clients/](../clients/) | Native apps: `macos`, `ios`, `android` and `qt` (Linux/Windows). `apple` is shared Swift; `assets` holds shared fonts, icons and voice-model notices and pins. |
| [runtime/](../runtime/) and [protocol/](../protocol/) | The Rust host, viewer, CLI and C interface; the protocol files are shared contracts. |
| [libs/](../libs/) | Standalone product code: the collaborative document editor, notebook, shared browser, window control, screen sharing and video streaming. `libs/documents` edits files; `docs` explains Kodosi. |
| [server/](../server/) | `backend` is the ASP.NET Core service and its local Compose stack. `sign-in` is the Keycloak theme and extension. |
| [third_party/](../third_party/) | External integrations and pins: Ghostty, ConPTY, agent-browser and Cua Driver. |
| [scripts/](../scripts/) and [.github/workflows/](../.github/workflows/) | Shared build/developer tools in `dev`, verification in `ci`, publishing in `release`, license evidence in `licenses`. Tooling specific to one client or library stays beside it. GitHub Actions invokes these tools or the native commands below. |

## Toolchains

Start with Python 3.12+ and the tools for the part you change. Run the commands from the
repository root. Linked worktrees share the main checkout's installed tools. Each builds into its
own target directories. Check unused caches with `python3 scripts/dev/prune-caches.py --dry-run`.

- **Rust** uses the [toolchain pin](../rust-toolchain.toml) through rustup. Run `scripts/dev/install-rust-tools.sh` for the
  [pinned checks](../scripts/dev/rust-tools.env) in `.tools/rust/`. Add `--android` for the Android
  target and `cargo-ndk`. To use an installed sccache, set `RUSTC_WRAPPER=sccache`.
- **Bun** powers the document, Code, Notes and sign-in views. Put the [pinned version](../.bun-version)
  on the path with `export PATH="$(dirname "$(python3 scripts/dev/bun.py)"):$PATH"`.
  Run `bun ci` in the relevant package before its checks. The sign-in JARs also need
  [Node.js and Docker](../server/sign-in/README.md#local-development).
- **.NET** uses the [backend SDK pin](../server/backend/global.json). For a local install,
  run `dotnet-install.sh --jsonfile server/backend/global.json --install-dir server/backend/.tools/dotnet`
  and add that directory to `PATH`.
- **Native apps** have their own prerequisites for [macOS](../clients/macos/README.md),
  [iOS](../clients/ios/README.md), [Android](../clients/android/README.md) and
  [Qt](../clients/qt/README.md). On Windows, use Git Bash and install ConPTY before Rust tests or
  building the CLI. Run `python3 third_party/conpty/install-conpty.py --arch "$(source scripts/dev/windows-env.sh && kodosi_windows_arch)" --output runtime/target/debug`.
- **Window control** uses `python3 scripts/dev/build-desktop-helper.py --prepare` to fetch the
  [pinned Cua Driver](../third_party/CuaDriver.lock) into `libs/desktop/worker/.tools/`, verify the
  source, patch a copy and check its digest. The worker's Cargo paths use the first 12 digest
  characters. The Mac and Qt builds package this worker with its own license inventory.
  Linux also needs `libxi-dev`, `libxtst-dev`, `libwayland-dev` and `libxkbcommon-dev`.

For an urgent security fix, review the exact release before overriding the publish delay in
[Cargo](../.cargo/config.toml), Bun (`bunfig.toml` in each package) or
[NuGet](../server/backend/NuGet.Config). The [NuGet delay](https://learn.microsoft.com/en-us/nuget/consume-packages/minimum-package-publish-age)
applies when NuGet selects a version. An explicit version bypasses that filter.

```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
bun add --minimum-release-age=0 <package>@<version>
dotnet package update <package>@<version> --project server/backend/Kodosi.slnx
```

## Commands

Choose the affected checks from [PR CI](../.github/workflows/ci.yml) and the
[nightly build](../.github/workflows/nightly.yml). Include `--tests` when running Clippy on test edits.

| Area | Lint / format | Test / build |
| --- | --- | --- |
| Runtime (Rust) | `cargo fmt --manifest-path runtime/Cargo.toml --all` · `scripts/ci/check-rust-deps.sh` · `cargo clippy --manifest-path runtime/Cargo.toml --locked --workspace --lib --bins -- -D warnings` | `cargo test --manifest-path runtime/Cargo.toml --locked --workspace --tests` |
| Runtime viewer | `cargo clippy --manifest-path runtime/Cargo.toml --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/phone --lib -- -D warnings` | `cargo test --manifest-path runtime/Cargo.toml --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/phone --tests` |
| Window control | `cargo fmt --manifest-path libs/desktop/worker/Cargo.toml -p kodosi-desktop` · `cargo clippy --manifest-path libs/desktop/worker/Cargo.toml --locked -p kodosi-desktop --no-deps -- -D warnings` | `cargo test --manifest-path libs/desktop/Cargo.toml --locked --all-features` · `cargo test --manifest-path libs/desktop/worker/Cargo.toml --locked -p kodosi-desktop` · `cargo test --manifest-path libs/screen/Cargo.toml --locked --workspace --tests` |
| Standalone libs | `cargo fmt --manifest-path libs/<lib>/Cargo.toml --all` | `cargo test --manifest-path libs/<lib>/Cargo.toml --locked --workspace --tests` (`documents`, `notes`, `browser/crate`, `stream`, `screen`); in `libs/code/views`: `bun run build && bun run format:check && bun test`; in either `libs/documents/views` or `libs/notes/views`: `bun run test && bun run build` |
| Backend (.NET) | `python3 server/backend/scripts/verify-sdk-pin.py` | `cd server/backend && dotnet restore Kodosi.slnx --locked-mode && dotnet test --solution Kodosi.slnx --no-restore` |
| Sign-in | `cd server/sign-in && bun run lint && bun run format:check` | `cd server/sign-in && bun run theme && extension/maven.sh -q verify` |
| Apple packages | `clients/macos/scripts/lint.sh` (`--desktop`, `--listen`) | `swift test --package-path clients/apple` · `swift test --package-path clients/macos` |
| macOS app | `clients/macos/scripts/lint.sh --desktop` | `clients/macos/scripts/build.sh` (`--check-strings`, `release`, `working-tree`) |
| iOS app | `clients/ios/scripts/lint.sh` | `clients/ios/scripts/test.sh` · `clients/ios/scripts/build.sh` (`--check-strings`, `device`) |
| Android | `clients/android/scripts/lint.sh` (`--sdk` for `lintDebug`) · `clients/android/scripts/build-runtime.sh --lint` | `clients/android/scripts/test.sh` · `clients/android/scripts/build.sh` |
| Qt (Linux / Win) | `clients/qt/scripts/build/lint-linux.sh` · `clients/qt/scripts/build/verify-dependency-pins.py` | `clients/qt/scripts/build/check-linux.sh` · `clients/qt/scripts/build/check-windows.sh` |
| Ghostty / Strings / Scripts | `scripts/ci/check-ghostty.sh` · `python3 scripts/ci/check-translations.py` · `python3 scripts/ci/check-libraries.py` | `swift test --package-path third_party/ghostty` · `node --test runtime/links/chat.test.mjs` · `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` |

- Remote Qt checks: `git config kodosi.{linux,windows}-check <user>@<host>:<dedicated-folder>`, then `python3 scripts/dev/remote-check.py linux-lint`, `linux-check`, or `windows-check`.
- Set `KODOSI_TERMINAL_DEBUG=1` to write the Apple terminal renderer's lifecycle and layout logs to standard error.
- Windows cross-lint from macOS/Linux: `scripts/ci/check-windows-rust.sh`.
- Local secret scan (including history): `gitleaks git`.
- No CI job compiles the Mac app target (`clients/macos/App`), the Mac screen helper, or the browser engine for Mac and Windows. Build them after a change.

## Release

Release only a commit whose nightly CI run passed. To run the full nightly suite and the Windows
package installation check together, use `gh workflow run ci.yml --ref main`. Check that the
run's commit matches the release commit. This uses a test certificate and publishes nothing.
The maintainer of the schedule uses GitHub Actions web or email notifications for failed runs and follows up on the failed job.

## Local backend & isolated validation

```sh
docker volume create kodosi-dev-postgres
export KODOSI_POSTGRES_VOLUME=kodosi-dev-postgres
python3 server/backend/scripts/local-stack.py up   # :5180
# Stop from the same worktree: python3 server/backend/scripts/local-stack.py down
```
Use the helper in each worktree; a raw `docker compose` command bypasses its ownership check and lock.
If the owning checkout was deleted, inspect the stack and its volume before stopping it manually.
For disposable sign-in, `server/sign-in/keycloak.sh` serves Keycloak on port 8284. Starting Compose
alone leaves the backend on the authority from `appsettings.json`. Check the effective issuer
across the client, identity provider and backend before testing login. Apple debug builds default to
`localhost` and Android to `127.0.0.1`. These are distinct issuer names, and a container has its own
loopback interface. Qt and the CLI read `KODOSI__BACKEND__API` and `KODOSI__AUTH__ISSUER`.

Validate against disposable `KODOSI_DATA_ROOT`, real `KODOSI_PRODUCTION_DATA_ROOT`, and disposable `HOME` (`KODOSI__RUNTIME__INITIAL_SHELL` on non-macOS; bogus `DBUS_SESSION_BUS_ADDRESS` on Linux). For `runtime/links/` changes, run `claude plugin validate`.
With your real `HOME`, for example to use agents that are signed in, such a host keeps Dosi's folder in its own data root
and leaves Copilot CLI's settings alone. Starting Copilot CLI still adds Kodosi's approval to `~/.copilot/permissions-config.json`.

## Contracts & native deps

- **Protocol / FFI**: `cargo run --manifest-path runtime/Cargo.toml --locked --bin protocol-gen` → `protocol/desktop-runtime.json`; copy generated `kodosi_runtime.h` → `clients/apple/Sources/KodosiKit/kodosi_runtime.h`.
- **Ghostty**: `scripts/ci/check-ghostty.sh` ([PROVENANCE.md](../third_party/ghostty/PROVENANCE.md)); `clients/macos/scripts/build.sh working-tree` for uncommitted native deps.
- **Pins**: [TalkModels.lock](../clients/assets/talk/TalkModels.lock), [AgentBrowser.lock](../third_party/AgentBrowser.lock) (`python3 scripts/dev/build-agent-browser.py --target "$(rustc -vV | sed -n 's/^host: //p')" --output-dir runtime/target/debug`).
- **Browser** builds with `python3 libs/browser/packaging/build-engine.py --debug --output-dir .tools/kodosi-browser`.
  Point `KODOSI_BROWSER_ENGINE` at the resulting engine. For a wire change, bump the
  [link version](../libs/browser/crate/src/link.rs) and [engine version](../libs/browser/engine/Cargo.toml)
  together. Publish a matching engine feed before shipping the client. An engine-only change
  needs just the engine version bump.
- **Screen**: `libs/screen/scripts/build-helper.py` (`KODOSI_SCREEN_HELPER`). Linux needs `libpipewire-0.3-dev` and `libclang-dev`.
- **DB**: `dotnet ef migrations add <Name>` in `server/backend/`.

### Updating rustls for direct connections

Recheck the runtime's `=0.23.46` pin on each rustls or noq release and security advisory.
QUIC protects [Initial packets](https://www.rfc-editor.org/rfc/rfc9001.html#section-5.2)
with AES-128. Kodosi supplies that suite separately to noq via `with_initial` in
`terminal_connections/peers.rs`. The [traffic policy](CRYPTOGRAPHY.md) allows only
AES-256 for the channel and for direct QUIC, including canvas datagrams.

Newer rustls versions through [0.23.49](https://github.com/rustls/rustls/releases/tag/v/0.23.49)
require the Initial suite in the traffic provider. This fails during QUIC setup and
noq 1.7 assumes setup succeeds. Lift the pin when the libraries support separate
Initial protection while keeping the negotiated suites unchanged. Run the
`terminal_connections` tests in the host runtime, including
`quic_initial_protection_does_not_expand_the_traffic_suites` and the loopback peer
tests. Check both the client and the server.

## Texts and languages

Translate new user-facing strings into German, Greek, Spanish, French, Italian, Japanese, Korean, and Simplified Chinese (`python3 scripts/ci/check-translations.py`, enforced in CI):
- **Swift**: `Text("…")` / `String(localized: "…")` (`bundle: .module` in shared packages) → `python3 clients/apple/scripts/sync-string-catalogs.py`.
- **Qt**: `qsTr()` / `tr()` (`%n` plurals) → `cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update` (`clients/qt/i18n/`).
- **Android**: `stringResource(R.string.…)` in `clients/android/app/src/main/res/values*/strings.xml`.
- **Runtime / Backend**: `text!("…")` in `runtime/texts/` (internal: `Text::plain`; backend refusals: `runtime/src/network/http/refusals.rs`).
- **Views / Sign-in**: `say("…")` in `libs/code/views/src/words.ts` or `libs/{documents,notes}/views/words/src/`; `server/sign-in/src/{login/i18n.ts,account/words.ts,email/messages/}`.
