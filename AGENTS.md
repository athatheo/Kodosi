# Kodosi

Read the [product decisions](docs/PRODUCT.md) first. For UI changes, read the client's
`PRODUCT.md` and `DESIGN.md`. For Ghostty, start with its [provenance](third_party/ghostty/PROVENANCE.md).
Kodosi ships the manuals and workspace templates in `runtime/skills/` to customers.

A Kodosi session has a terminal. A provider owns a conversation. A device session is a sign-in.

## Product boundaries

- Keep shared behavior in `runtime/` and standalone libraries independent of Kodosi.
- Keep full terminal control without sandboxing or permission tiers. Trust participants and their
  agents. Ask the owner in the app before giving anyone new access. Preserve end-to-end encryption,
  identity continuity, bounded resource use and ordered terminal state.
- Leave execution, permissions, settings and conversation storage to the provider. Use disposable
  data for validation. Do not reset live databases or touch real provider data or working files.
- Devices update together. Skip compatibility shims for old builds, saved data and protocol
  versions. Add a new EF Core migration for live database changes.

## Working here

- Keep dependencies local to the project. Use a fresh worktree from `origin/main` unless your own
  is clean, merged and idle with no unpublished work. Keep at most four idle worktrees per machine.
  Leave other people's worktrees alone. Stop simulators, emulators and containers you start.
- Use the [affected checks](docs/DEVELOPMENT.md#commands). Verify UI changes in the target app
  and contract changes with a consumer. Keep tests only for security, encryption, consent,
  auth/sharing boundaries, protocol/FFI contracts, provider-data safety, or data loss. Avoid
  smoke drivers, constant/default/mock tests, and timing-dependent tests.
- Translate new [user-facing text](docs/DEVELOPMENT.md#texts-and-languages) and update translated
  guides with the originals. Keep design rationale in the relevant document and implementation
  details in code.
