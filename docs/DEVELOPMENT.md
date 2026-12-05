# Development

See [AGENTS.md](../AGENTS.md) for layout/rules and [ARCHITECTURE.md](ARCHITECTURE.md) for boundaries.

## Toolchains

Install Python 3.12+ and only the toolchains you touch (all project-local):
- **Rust**: [rust-toolchain.toml](../rust-toolchain.toml); `scripts/install-rust-tools.sh` (`--android` adds Android target + `cargo-ndk`) installs tools pinned in [scripts/rust-tools.env](../scripts/rust-tools.env) into `.tools/rust/`. Set `rustc-wrapper = "sccache"` in `~/.cargo/config.toml` (`SCCACHE_ALLOW_INCREMENTAL=1` and `MACOSX_DEPLOYMENT_TARGET` are set in [.cargo/config.toml](../.cargo/config.toml)).
- **.NET / Bun / Maven**: [backend/global.json](../backend/global.json) (`backend/.tools/dotnet/`), [.bun-version](../.bun-version) (`python3 scripts/bun.py` → `.tools/bun/`), `.tools/maven/`.
- **Clients**: [macOS](../clients/macos/README.md), [iOS](../clients/ios/README.md), [Android](../clients/android/README.md), [Qt](../clients/qt/README.md). On Windows, run scripts in Git Bash.
- **Worktrees**: share `.tools/` with isolated build dirs. Clean stale caches with `python3 scripts/prune-caches.py --dry-run`.

Override publish-age cooldowns ([.cargo/config.toml](../.cargo/config.toml), `bunfig.toml`, [backend/NuGet.Config](../backend/NuGet.Config)) for urgent security fixes:
```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
bun add --minimum-release-age=0 <package>@<version>
dotnet package update <package>@<version> --project backend/Kodosi.slnx
```

## Commands

Run each subsystem's native tool directly; CI enforces the full matrix per path filter.

| Area | Lint / format (no builds) | Test / build |
| --- | --- | --- |
| Runtime (Rust) | `cargo fmt --manifest-path runtime/Cargo.toml --all` · `scripts/check-rust-deps.sh` | `cargo clippy --manifest-path runtime/Cargo.toml --locked --workspace --lib --bins -- -D warnings` · `cargo test --manifest-path runtime/Cargo.toml --locked --workspace --tests` |
| Runtime viewer | `cargo clippy --manifest-path runtime/Cargo.toml --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/talk --lib -- -D warnings` | `cargo test --manifest-path runtime/Cargo.toml --locked -p kodosi-ffi-c --no-default-features --features talk --tests` |
| Standalone libs | `cargo fmt --manifest-path <lib>/Cargo.toml --all` | `cargo test --manifest-path <lib>/Cargo.toml --locked --workspace --tests` (`documents`, `notes`, `browser/crate`, `stream`, `screen`); views: `cd {documents,notes}/views && "$(python3 ../../scripts/bun.py)" run test` |
| Backend (.NET) | `python3 backend/scripts/verify-sdk-pin.py` | `cd backend && dotnet restore Kodosi.slnx --locked-mode && dotnet test --solution Kodosi.slnx --no-restore` |
| Sign-in | `cd sign-in && "$(python3 ../scripts/bun.py)" run lint` | `cd sign-in && "$(python3 ../scripts/bun.py)" run build && extension/maven.sh -q verify` |
| Apple packages | `clients/macos/scripts/lint.sh` | `swift test --package-path clients/apple` · `swift test --package-path clients/macos` · `swift test --package-path clients/macos/Listen` |
| macOS app | `clients/macos/scripts/lint.sh` | `clients/macos/scripts/build.sh` (`--check-strings`, `release`, `working-tree`) |
| iOS app | `clients/ios/scripts/lint.sh` | `clients/ios/scripts/build.sh` (`--check-strings`, `device`) · `clients/ios/scripts/test.sh` |
| Android | `clients/android/scripts/lint.sh` | `clients/android/scripts/test.sh` · `clients/android/scripts/build.sh` |
| Qt (Linux / Win) | `clients/qt/scripts/build/verify-dependency-pins.py` | `clients/qt/scripts/build/check-linux.sh` · `clients/qt/scripts/build/check-windows.sh` |
| Ghostty / Strings / Scripts | `scripts/check-ghostty.sh` · `python3 scripts/check-translations.py` | `swift test --package-path terminal/ghostty` · `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` |

- Remote Qt checks: `git config kodosi.{linux,windows}-check <user>@<host>:<dedicated-folder>`, then `python3 scripts/remote-check.py linux-check` or `windows-check` (or `gh workflow run "Linux app" --ref <branch>`).
- Windows cross-lint from macOS/Linux: `scripts/check-windows-rust.sh`.
- Secret scan: `gitleaks git` ([.gitleaksignore](../.gitleaksignore)).

## Local backend & isolated validation

```sh
docker volume create kodosi-dev-postgres
export KODOSI_POSTGRES_VOLUME=kodosi-dev-postgres
python3 scripts/worktree.py own backend claim && docker compose up --build --detach --wait   # :5180
# Stop: docker compose down && python3 scripts/worktree.py own backend release
```
Disposable Keycloak: `sign-in/keycloak.sh` (`:8284`). Debug Apple/Android builds target `127.0.0.1:5180` / `:8284`; Qt/CLI use `KODOSI__BACKEND__API` and `KODOSI__AUTH__ISSUER`.

Validate against disposable `KODOSI_DATA_ROOT`, real `KODOSI_PRODUCTION_DATA_ROOT`, and disposable `HOME` (`KODOSI__RUNTIME__INITIAL_SHELL` on non-macOS; bogus `DBUS_SESSION_BUS_ADDRESS` on Linux). For `runtime/links/` changes, run `claude plugin validate`.

## Contracts & native deps

- **Protocol / FFI**: `cargo run --manifest-path runtime/Cargo.toml --locked --bin protocol-gen` → `protocol/desktop-runtime.json`; copy generated `kodosi_runtime.h` → `clients/apple/Sources/KodosiKit/kodosi_runtime.h`.
- **Ghostty**: `scripts/check-ghostty.sh` ([PROVENANCE.md](../terminal/ghostty/PROVENANCE.md)); `clients/macos/scripts/build.sh working-tree` for uncommitted native deps.
- **Prebuilt dev runtime**: [Runtime.lock](../Runtime.lock) pins CI-built dev libraries (`macos-arm64`, `ios-arm64-sim`, `android-arm64`) by source-input SHA-256. Dev builds download & verify automatically when Rust inputs match `Runtime.lock` and build from source automatically whenever Rust changes (or set `KODOSI_RUNTIME_FROM_SOURCE=1`). Release/dist/WorkingTreeValidation always compile from source.
- **Pins**: [TalkModels.lock](../TalkModels.lock), [AgentBrowser.lock](../AgentBrowser.lock) (`python3 scripts/build-agent-browser.py --target "$(rustc -vV | sed -n 's/^host: //p')" --output-dir runtime/target/debug`).
- **Browser**: `python3 browser/build/build-engine.py --debug --output-dir .tools/kodosi-browser` → `KODOSI_BROWSER_ENGINE`. Bump `VERSION` in `browser/crate/src/link.rs` (protocol) or `browser/engine/Cargo.toml` (engine).
- **Screen**: `screen/build/build-helper.py` (`KODOSI_SCREEN_HELPER`). Linux needs `libpipewire-0.3-dev` and `libclang-dev`.
- **DB**: `dotnet ef migrations add <Name>` in `backend/`.

## Texts and languages

Translate new user-facing strings into German, Greek, Spanish, French, Italian, Japanese, Korean, and Simplified Chinese (`python3 scripts/check-translations.py`, enforced in CI):
- **Swift**: `Text("…")` / `String(localized: "…")` (`bundle: .module` in shared packages) → `python3 clients/apple/scripts/sync-string-catalogs.py`.
- **Qt**: `qsTr()` / `tr()` (`%n` plurals) → `cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update` (`clients/qt/i18n/`).
- **Android**: `stringResource(R.string.…)` in `clients/android/app/src/main/res/values*/strings.xml`.
- **Runtime / Backend**: `text!("…")` in `runtime/texts/` (internal: `Text::plain`; backend refusals: `backend_refusals()` in `runtime/src/network/http.rs`).
- **Views / Sign-in**: `say("…")` in `{documents,notes}/views/words/src/`; `sign-in/src/{login/i18n.ts,account/words.ts,email/messages/}`.
