# Development

See [AGENTS.md](../AGENTS.md) for layout/rules and [ARCHITECTURE.md](ARCHITECTURE.md) for boundaries.

## Toolchains

Install `just`, Python 3.12+, and only the toolchains you touch (all project-local):
- **Rust**: [rust-toolchain.toml](../rust-toolchain.toml); `just rust-tools-install` installs `cargo-deny`/`cargo-machete` into `.tools/rust/`. Set `rustc-wrapper = "sccache"` in `~/.cargo/config.toml` (`SCCACHE_ALLOW_INCREMENTAL=1` is exported automatically).
- **.NET / Bun / Maven**: [backend/global.json](../backend/global.json) (`backend/.tools/dotnet/`), [.bun-version](../.bun-version) (`.tools/bun/`), `.tools/maven/`.
- **Clients**: [macOS](../clients/macos/README.md), [iOS](../clients/ios/README.md), [Android](../clients/android/README.md), [Qt](../clients/qt/README.md). On Windows, run `just` in Git Bash.
- **Worktrees**: share `.tools/` with isolated build dirs and per-toolchain lane locks (`rust`, `mac`, `ios`, `android`, `backend`). Clean stale caches with `just prune-caches --dry-run`.

Override publish-age cooldowns ([.cargo/config.toml](../.cargo/config.toml), `bunfig.toml`, [backend/NuGet.Config](../backend/NuGet.Config)) for urgent security fixes:
```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
bun add --minimum-release-age=0 <package>@<version>
dotnet package update <package>@<version> --project backend/Kodosi.slnx
```

## Checks (`just --list` for all)

- `just check` — runs checks for touched subsystems in parallel across toolchain lanes (`--list`, `--verbose`, `--fail-fast`, `--only <recipe>`). Auto-formats locally (strict `--check` in CI); full logs in `/tmp/kodosi-check/`.
- Remote Qt checks: `git config kodosi.{linux,windows}-check <user>@<host>:<dedicated-folder>` (or `gh workflow run "Linux app" --ref <branch>`).
- Secret scan: `gitleaks git` ([.gitleaksignore](../.gitleaksignore)).

## Local backend & isolated validation

```sh
docker volume create kodosi-dev-postgres
export KODOSI_POSTGRES_VOLUME=kodosi-dev-postgres
just backend-docker-run   # :5180; stop with: just backend-docker-stop
```
Disposable Keycloak: `sign-in/keycloak.sh` (`:8284`). Debug Apple/Android builds target `127.0.0.1:5180` / `:8284`; Qt/CLI use `KODOSI__BACKEND__API` and `KODOSI__AUTH__ISSUER`.

Validate against disposable `KODOSI_DATA_ROOT`, real `KODOSI_PRODUCTION_DATA_ROOT`, and disposable `HOME` (`KODOSI__RUNTIME__INITIAL_SHELL` on non-macOS; bogus `DBUS_SESSION_BUS_ADDRESS` on Linux). For `runtime/links/` changes, run `claude plugin validate`.

## Contracts & native deps

- **Protocol / FFI**: `just protocol-gen` → `protocol/desktop-runtime.json`; copy generated `kodosi_runtime.h` → `clients/apple/Sources/KodosiKit/kodosi_runtime.h`.
- **Ghostty**: `just ghostty-check` ([PROVENANCE.md](../terminal/ghostty/PROVENANCE.md)); `just --justfile clients/macos/justfile working-tree-build` for uncommitted native deps.
- **Pins**: [TalkModels.lock](../TalkModels.lock), [AgentBrowser.lock](../AgentBrowser.lock) (`just agent-browser-build`).
- **Browser**: `just browser-engine-build` → `KODOSI_BROWSER_ENGINE`. Bump `VERSION` in `browser/crate/src/link.rs` (protocol) or `browser/engine/Cargo.toml` (engine).
- **Screen**: `screen/build/build-helper.py` (`KODOSI_SCREEN_HELPER`). Linux needs `libpipewire-0.3-dev` and `libclang-dev`.
- **DB**: `dotnet ef migrations add <Name>` in `backend/`.

## Texts and languages

Translate new user-facing strings into German, Greek, Spanish, French, Italian, Japanese, Korean, and Simplified Chinese (`just translations-check`, enforced in CI):
- **Swift**: `Text("…")` / `String(localized: "…")` (`bundle: .module` in shared packages) → `just apple-strings-sync`.
- **Qt**: `qsTr()` / `tr()` (`%n` plurals) → `just linux-strings-sync` (`clients/qt/i18n/`).
- **Android**: `stringResource(R.string.…)` in `clients/android/app/src/main/res/values*/strings.xml`.
- **Runtime / Backend**: `text!("…")` in `runtime/texts/` (internal: `Text::plain`; backend refusals: `backend_refusals()` in `runtime/src/network/http.rs`).
- **Views / Sign-in**: `say("…")` in `{documents,notes}/views/words/src/`; `sign-in/src/{login/i18n.ts,account/words.ts,email/messages/}`.
