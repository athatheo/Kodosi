# Kodosi

Native app for people and coding agents sharing terminals, canvas, and projects. Read [PRODUCT.md](PRODUCT.md); before editing a client UI, read its `PRODUCT.md` and `DESIGN.md`.

## Layout

- `runtime/`: Rust host/viewer runtime, `kodosi` CLI, C FFI (mobile uses viewer build).
- `backend/`: ASP.NET Core relay & metadata server (never reads terminal text).
- `clients/{macos,ios}/` (shared Swift in `clients/apple/`), `clients/qt/` (Linux/Windows), `clients/android/`. Shared logic belongs in `runtime/`.
- `documents/`, `notes/`, `browser/`, `stream/`, `screen/`: standalone libraries (never import Kodosi).
- `sign-in/`: Keycloak theme & extension. `protocol/`: shared contracts. `terminal/ghostty/`: pinned Ghostty (read `PROVENANCE.md` first).

## Rules

- Full terminal control: no permission tiers, sandboxing, or agent workflow machinery.
- Sharing means trust, except any change letting someone new in asks the owner in-app first. Preserve E2E encryption, explicit sharing, identity continuity, bounded resources, and ordered terminal state.
- Keep provider execution, permissions, settings, and conversation storage with the provider. Never reset live DBs or touch real provider credentials, conversations, memory, or working files.
- Lockstep releases: no backward-compatibility shims for old builds, saved data, or protocol versions. Live DB changes still require a new EF Core migration.
- Terminology: `session` = Kodosi session, `terminal` = its screen/process, `conversation` = provider session, `device session` = device sign-in.
- Keep code self-explanatory (comment only platform bugs or security invariants). Delete unused code, settings, strings, assets, scripts, and tests.
- Keep tests only for security, encryption, consent, auth/sharing boundaries, protocol/FFI contracts, provider-data safety, or data loss. No smoke drivers, constant/default/mock tests, or slow timing tests.

## Checks & docs

- Keep dependencies project-local; write the full change first and validate in the running app on the target platform.
- Run `just check` once before PR in the foreground with max timeout (never poll or redirect). It auto-formats locally, runs only touched subsystems on this platform (`--all-platforms` for cross-platform lints/fan-out), caches unchanged passes, and prints compact diagnostics. Run `just fix` to sync protocol/Apple strings.
- Never wrap scripts/servers in `scripts/worktree.py turn` or spawn subagents just to run checks. Stop simulators/emulators/containers you start; remove worktrees after merge.
- Write English while iterating (`translations-check` is advisory locally, enforced in CI); translate new user-facing strings into all 8 languages before merge ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md#texts-and-languages)).
- State each doc fact once without implementation walkthroughs or changelogs: user docs + `docs/<lang>/` (`README.md`, `docs/GETTING_STARTED.md`, `docs/SECURITY.md`), design (`PRODUCT.md`, client `PRODUCT.md`/`DESIGN.md`, `docs/ARCHITECTURE.md`, `docs/CRYPTOGRAPHY.md`), dev (`docs/DEVELOPMENT.md`, `docs/SELF-HOSTING.md`, subproject `README.md`).
