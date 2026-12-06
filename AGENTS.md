# Kodosi

Native app for people and coding agents sharing terminals, canvas, and projects. Read [PRODUCT.md](docs/PRODUCT.md); before editing a client UI, read its `PRODUCT.md` and `DESIGN.md`.

See the [repository layout](docs/DEVELOPMENT.md#repository-layout). Shared app logic belongs in `runtime/`; libraries in `libs/` never import Kodosi. Read [Ghostty provenance](third_party/ghostty/PROVENANCE.md) before changing Ghostty.

## Rules

- Full terminal control: no permission tiers, sandboxing, or agent workflow machinery.
- Sharing means trust, except any change letting someone new in asks the owner in-app first. Preserve E2E encryption, explicit sharing, identity continuity, bounded resources, and ordered terminal state.
- Keep provider execution, permissions, settings, and conversation storage with the provider. Never reset live DBs or touch real provider credentials, conversations, memory, or working files.
- Lockstep releases: no backward-compatibility shims for old builds, saved data, or protocol versions. Live DB changes still require a new EF Core migration.
- Terminology: `session` = Kodosi session, `terminal` = its screen/process, `conversation` = provider session, `device session` = device sign-in.
- Keep code self-explanatory (comment only platform bugs or security invariants). Delete unused code, settings, strings, assets, scripts, and tests.
- Keep tests only for security, encryption, consent, auth/sharing boundaries, protocol/FFI contracts, provider-data safety, or data loss. No smoke drivers, constant/default/mock tests, or slow timing tests.
- Keep dependencies project-local. After an edit, run one affected native check. Before handoff, check a user-facing change in the running app on its target platform and a changed contract with its consumer. Do not repeat checks on unchanged inputs. See [commands](docs/DEVELOPMENT.md#commands).
- Translate new user-facing strings into all 8 languages before merge ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md#texts-and-languages)); run `python3 scripts/ci/check-translations.py` when ready.
- Stop simulators/emulators/containers you start. Reuse your own idle worktree only after its work has merged, with no unpublished commits or changes and no process still using it. Fetch and start the next branch at `origin/main`. Otherwise use a new worktree. Keep at most four idle worktrees per machine; never take over or remove someone else's.
- State each doc fact once without walkthroughs or changelogs: user docs + `docs/<lang>/` (`README.md`, `docs/GETTING_STARTED.md`, `docs/SECURITY.md`), design (`docs/PRODUCT.md`, client `PRODUCT.md`/`DESIGN.md`, `docs/ARCHITECTURE.md`, `docs/CRYPTOGRAPHY.md`), dev (`docs/DEVELOPMENT.md`, `docs/SELF-HOSTING.md`, subproject `README.md`).
