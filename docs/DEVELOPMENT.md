# Development

See [AGENTS.md](../AGENTS.md) for contribution rules and [ARCHITECTURE.md](ARCHITECTURE.md) for how the parts fit together.

## Repository layout

| Where | What lives there |
|---|---|
| [clients/](../clients/) | Native apps: `macos`, `ios`, `android` and `qt` (Linux/Windows). `apple` is shared Swift; `assets` holds shared fonts, icons and voice-model notices and pins. |
| [runtime/](../runtime/) and [protocol/](../protocol/) | The Rust host, viewer, CLI and C interface; the protocol files are shared contracts. |
| [libs/](../libs/) | Standalone product code: the document editor (including its own desktop app), notebook, shared browser, window control, screen sharing and video streaming. `libs/documents` edits files; `docs` explains Kodosi. |
| [server/](../server/) | `backend` is the ASP.NET Core service and its local Compose stack. `sign-in` is the Keycloak theme and extension. |
| [third_party/](../third_party/) | External integrations and pins: Ghostty, ConPTY, agent-browser and Cua Driver. |
| [scripts/](../scripts/) and [.github/workflows/](../.github/workflows/) | Shared build/developer tools in `dev`, verification in `ci`, publishing in `release`, license evidence in `licenses`. Tooling specific to one client or library stays beside it. GitHub Actions invokes these tools or the native commands below. |

## Toolchains

Install Python 3.12+ and only the toolchains you touch (all project-local):
- **Rust**: [rust-toolchain.toml](../rust-toolchain.toml); `scripts/dev/install-rust-tools.sh` (`--android` adds Android target + `cargo-ndk`) installs tools pinned in [scripts/dev/rust-tools.env](../scripts/dev/rust-tools.env) into `.tools/rust/`. Set `rustc-wrapper = "sccache"` in `~/.cargo/config.toml` (`SCCACHE_ALLOW_INCREMENTAL=1` and `MACOSX_DEPLOYMENT_TARGET` are set in [.cargo/config.toml](../.cargo/config.toml)).
- **.NET / Bun / Maven**: install the SDK pinned in [server/backend/global.json](../server/backend/global.json) (system-wide, or `dotnet-install.sh --jsonfile server/backend/global.json --install-dir server/backend/.tools/dotnet` and put that folder on `PATH`); `python3 scripts/dev/bun.py` installs the Bun pinned in [.bun-version](../.bun-version) into `.tools/bun/` and prints its path (`documents` tests need it on `PATH`: `export PATH="$(dirname "$(python3 scripts/dev/bun.py)"):$PATH"`); `.tools/maven/`.
- **Clients**: [macOS](../clients/macos/README.md), [iOS](../clients/ios/README.md), [Android](../clients/android/README.md), [Qt](../clients/qt/README.md). On Windows, run scripts in Git Bash, and install the pinned ConPTY once before Rust tests or `--bin kodosi`: `python3 third_party/conpty/install-conpty.py --arch "$(source scripts/dev/windows-env.sh && kodosi_windows_arch)" --output runtime/target/debug`.
- **Worktrees**: share installed tools, not Cargo targets. Keep the existing app-specific build directories. Do not copy a live `target/` to seed a new checkout. Preview stale caches with `python3 scripts/dev/prune-caches.py --dry-run`.
- **Window control**: `python3 scripts/dev/build-desktop-helper.py --prepare` fetches the revision in
  [CuaDriver.lock](../third_party/CuaDriver.lock) into `libs/desktop/worker/.tools/`, verifies the
  source lock, applies the reviewed patch to a copy and checks the resulting digest. The worker's
  Cargo paths use the first 12 characters of the patched SDK digest.
  No installed Cua command or service is used. Linux also needs `libxi-dev` and `libxtst-dev`.
  The Mac and Qt builds package the worker and generate its own license inventory for release.

Override publish-age cooldowns ([.cargo/config.toml](../.cargo/config.toml), `bunfig.toml`, [server/backend/NuGet.Config](../server/backend/NuGet.Config)) for urgent security fixes:
```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
bun add --minimum-release-age=0 <package>@<version>
dotnet package update <package>@<version> --project server/backend/Kodosi.slnx
```

## Commands

[CI](../.github/workflows/ci.yml) selects checks for pull requests, dependency merges, nights and weeks. Use the affected command below, not the whole table. For a test edit, add `--tests` to Rust Clippy or run the relevant test.

| Area | Lint / format | Test / build |
| --- | --- | --- |
| Runtime (Rust) | `cargo fmt --manifest-path runtime/Cargo.toml --all` · `scripts/ci/check-rust-deps.sh` · `cargo clippy --manifest-path runtime/Cargo.toml --locked --workspace --lib --bins -- -D warnings` | `cargo test --manifest-path runtime/Cargo.toml --locked --workspace --tests` |
| Runtime viewer | `cargo clippy --manifest-path runtime/Cargo.toml --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/talk --lib -- -D warnings` | `cargo test --manifest-path runtime/Cargo.toml --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/talk --tests` |
| Window control | `cargo fmt --manifest-path libs/desktop/worker/Cargo.toml -p kodosi-desktop` · `cargo clippy --manifest-path libs/desktop/worker/Cargo.toml --locked -p kodosi-desktop --no-deps -- -D warnings` | `cargo test --manifest-path libs/desktop/Cargo.toml --locked --all-features` · `cargo test --manifest-path libs/desktop/worker/Cargo.toml --locked -p kodosi-desktop` · `cargo test --manifest-path libs/screen/Cargo.toml --locked --workspace --tests` |
| Standalone libs | `cargo fmt --manifest-path libs/<lib>/Cargo.toml --all` | `cargo test --manifest-path libs/<lib>/Cargo.toml --locked --workspace --tests` (`documents`, `notes`, `browser/crate`, `stream`, `screen`); in either `libs/documents/views` or `libs/notes/views`: `"$(python3 ../../../scripts/dev/bun.py)" run test` |
| Backend (.NET) | `python3 server/backend/scripts/verify-sdk-pin.py` | `cd server/backend && dotnet restore Kodosi.slnx --locked-mode && dotnet test --solution Kodosi.slnx --no-restore` |
| Sign-in | `cd server/sign-in && "$(python3 ../../scripts/dev/bun.py)" run lint` | `cd server/sign-in && "$(python3 ../../scripts/dev/bun.py)" run build && extension/maven.sh -q verify` |
| Apple packages | `clients/macos/scripts/lint.sh` (`--desktop`, `--listen`) | `swift test --package-path clients/apple` · `swift test --package-path clients/macos` · `swift test --package-path clients/macos/Listen` |
| macOS app | `clients/macos/scripts/lint.sh --desktop` | `clients/macos/scripts/build.sh` (`--check-strings`, `release`, `working-tree`) |
| iOS app | `clients/ios/scripts/lint.sh` | `clients/ios/scripts/test.sh` · `clients/ios/scripts/build.sh` (`--check-strings`, `device`) |
| Android | `clients/android/scripts/lint.sh` (`--sdk` for `lintDebug`) · `clients/android/scripts/build-runtime.sh --lint` | `clients/android/scripts/test.sh` · `clients/android/scripts/build.sh` |
| Qt (Linux / Win) | `clients/qt/scripts/build/lint-linux.sh` · `clients/qt/scripts/build/verify-dependency-pins.py` | `clients/qt/scripts/build/check-linux.sh` · `clients/qt/scripts/build/check-windows.sh` |
| Ghostty / Strings / Scripts | `scripts/ci/check-ghostty.sh` · `python3 scripts/ci/check-translations.py` | `swift test --package-path third_party/ghostty` · `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` |

- Remote Qt checks: `git config kodosi.{linux,windows}-check <user>@<host>:<dedicated-folder>`, then `python3 scripts/dev/remote-check.py linux-lint`, `linux-check`, or `windows-check`.
- Set `KODOSI_TERMINAL_DEBUG=1` to write the Apple terminal renderer's lifecycle and layout logs to standard error.
- Windows cross-lint from macOS/Linux: `scripts/ci/check-windows-rust.sh`.
- Local secret scan (including history): `gitleaks git`.

## Release

Release only a commit whose nightly CI run passed. The maintainer of the schedule uses GitHub Actions web or email notifications for failed runs and follows up on the failed job.

## Local backend & isolated validation

```sh
docker volume create kodosi-dev-postgres
export KODOSI_POSTGRES_VOLUME=kodosi-dev-postgres
python3 server/backend/scripts/local-stack.py up   # :5180
# Stop from the same worktree: python3 server/backend/scripts/local-stack.py down
```
Use the helper in each worktree; a raw `docker compose` command bypasses its ownership check and lock.
If the owning checkout was deleted, inspect the stack and its volume before stopping it manually.
Disposable Keycloak: `server/sign-in/keycloak.sh` (`:8284`). Debug Apple/Android builds target `127.0.0.1:5180` / `:8284`; Qt/CLI use `KODOSI__BACKEND__API` and `KODOSI__AUTH__ISSUER`.

Validate against disposable `KODOSI_DATA_ROOT`, real `KODOSI_PRODUCTION_DATA_ROOT`, and disposable `HOME` (`KODOSI__RUNTIME__INITIAL_SHELL` on non-macOS; bogus `DBUS_SESSION_BUS_ADDRESS` on Linux). For `runtime/links/` changes, run `claude plugin validate`.

## Contracts & native deps

- **Protocol / FFI**: `cargo run --manifest-path runtime/Cargo.toml --locked --bin protocol-gen` → `protocol/desktop-runtime.json`; copy generated `kodosi_runtime.h` → `clients/apple/Sources/KodosiKit/kodosi_runtime.h`.
- **Ghostty**: `scripts/ci/check-ghostty.sh` ([PROVENANCE.md](../third_party/ghostty/PROVENANCE.md)); `clients/macos/scripts/build.sh working-tree` for uncommitted native deps.
- **Pins**: [TalkModels.lock](../clients/assets/talk/TalkModels.lock), [AgentBrowser.lock](../third_party/AgentBrowser.lock) (`python3 scripts/dev/build-agent-browser.py --target "$(rustc -vV | sed -n 's/^host: //p')" --output-dir runtime/target/debug`).
- **Browser**: `python3 libs/browser/packaging/build-engine.py --debug --output-dir .tools/kodosi-browser` → `KODOSI_BROWSER_ENGINE`. Bump `VERSION` in `libs/browser/crate/src/link.rs` (protocol) or `libs/browser/engine/Cargo.toml` (engine).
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
- **Runtime / Backend**: `text!("…")` in `runtime/texts/` (internal: `Text::plain`; backend refusals: `backend_refusals()` in `runtime/src/network/http.rs`).
- **Views / Sign-in**: `say("…")` in `libs/{documents,notes}/views/words/src/`; `server/sign-in/src/{login/i18n.ts,account/words.ts,email/messages/}`.
