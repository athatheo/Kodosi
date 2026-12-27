# Ghostty provenance and updates

This integration originated from `Lakr233/libghostty-spm` tag `1.3.1` (commit
`b0930320739324886590e865d571eb5dd7073912`). The UIKit view adapts that commit's iOS code.
Preserve its MIT attribution alongside Ghostty's license. This is not an official Ghostty
distribution.

## Version pins

- `MacOSGhostty.ref`, `LinuxGhostty.ref`, `WindowsGhostty.ref`, and `AndroidGhostty.ref` pin the
  upstream Ghostty commit per platform (iOS shares the macOS ref).
- `Ghostty.lock` records those commits and the archive digests of prebuilt artifacts in
  `Vendor/`, while each artifact's `.version` file logs its exact build inputs and outputs.
- Build flags live in `NativeBuild.env` (Apple), `LinuxVtBuild.env`, `WindowsVtBuild.env`, and
  `AndroidVtBuild.env` (which also pins the Android NDK).
- `Toolchain.env` pins Zig. `scripts/install-zig.sh` applies `Patches/zig`.
- `VERSION` tracks this wrapper package version, not Ghostty's version.

Run `../../scripts/ci/check-ghostty.sh` to verify pins, digests, and notices without rebuilding. On macOS,
`./scripts/build.sh` also runs the Zig tests that the patches add, in Ghostty's tests and in
libghostty-vt's, and fails when one of them does not run. The Windows Ghostty library workflow
rebuilds the Windows x64 artifact from a clean checkout and compares its manifest and headers
against the committed copy.

## Updating Ghostty

1. Rebase `Patches/ghostty` onto the new upstream commit and drop any patches merged upstream.
2. Run `./scripts/build.sh` on each host platform and `./scripts/build.sh --android` on macOS or
   Linux with the pinned NDK. For Windows x64, commit the artifact produced by the Windows Ghostty
   library workflow.
3. Update third-party notices from the real source and build outputs.
4. If a VT header changed or the runtime needs a new symbol, update the allowlist in
   `runtime/crates/ghostty-vt-sys/generate-bindings.sh` and run it once, on any platform (requires
   network access, `libclang`, and `rustfmt`).
5. Update `ghostty_version!` in `runtime/crates/kodosi-pty/src/lib.rs` to match the version in the
   new commit's `build.zig.zon` (reported to programs running inside terminals).
6. Refresh `Ghostty.lock` from the `.version` files, run `./scripts/test.sh`, `../../scripts/ci/check-ghostty.sh`,
   and `cargo test --manifest-path runtime/Cargo.toml --locked --workspace --tests`, and test terminals interactively in the apps.
7. Commit the patches, prebuilt artifacts, notices, bindings, and caller changes together.

Preserve all required licenses and corresponding source for shipped artifacts. Keep
`GHOSTTY_BUILD_I18N=false`: Ghostty's translations would link the LGPL libintl, whose source and
relinking materials would then have to ship with every app.
