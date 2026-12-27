# Media assets

The opening GIF uses the desktop and phone illustration from [kodosi.com](https://kodosi.com).
Only the phone messages animate. The repository uses the website's [social preview](github-social.png).
Upload it in the repository's **Settings** under **Social preview**.

The other examples use the Mac and iPhone apps’ SwiftUI views and the built-in editors. The
files, people and conversations are fictional. The GIFs show staged interactions, not recordings
of live agents. The voice and meeting examples use sample text, not microphone or call audio.
The remote folder and browser content are illustrations. Narrow screens show close-ups.
Each animation has a still alternative for readers who prefer reduced motion.

When replacing an asset:

- Render the views with synthetic data, or use a disposable database and a dedicated
  `KODOSI_DATA_ROOT` per demo user (see
  [isolated validation](../DEVELOPMENT.md#local-backend--isolated-validation)).
- Configure `<KODOSI_DATA_ROOT>/harness-home/.zshrc` with a neutral prompt.
- Keep real accounts, sessions, hostnames, and local paths out of captures. Strip image metadata and
  preserve the existing filename.

## Credits

The Kodosi logo, interface, lake and game illustrations, and notebook sketch are project assets.
Terminal text uses JetBrains Mono under the
[SIL Open Font License](../../third_party/ghostty/ThirdPartyNotices/licenses/jetbrains-mono-OFL-1.1.txt).
Claude and Codex icons come from [LobeHub](../../clients/apple/Notices/LobeHub-Icons-MIT.txt).
The Copilot icon comes from [Primer Octicons](../../clients/apple/Notices/Primer-Octicons-MIT.txt). See
[provider icon attributions](../../clients/apple/Notices/Provider-Icons.txt). All third-party
product names and trademarks belong to their respective owners and do not imply endorsement.
