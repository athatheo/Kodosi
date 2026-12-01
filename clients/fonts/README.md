# Kodosi fonts

Both fonts carry the Kodosi icons of `clients/icons/svg` in the Private Use Area, from U+E400, with
the same code point for each icon. The fonts do not follow a change of an icon by themselves. A
program outside this repository, which needs fontTools, builds both fonts again from
`clients/icons/svg`: it keeps each icon's code point and gives a new icon the first free one. Commit
both new fonts, then run the Apple apps' `generate-icons.py`, which copies Kodosi NF into them; the
Mac and iPhone checks fail until that copy matches.

- `KodosiNF-Heavy.otf` is Kodosi NF: the Kodosi capitals, Greek capitals and digits, drawn from the
  wordmark and the logo's K. The apps set people's initials in it.
- `KodosiNFMono-*.ttf` is Kodosi NF Mono, a terminal font: JetBrains Mono as patched by Nerd Fonts
  3.2.1, with the Kodosi icons added. Like the Nerd icons, a Kodosi icon is two cells wide on a
  one-cell advance, so a space must follow it. The Mac, Linux and Windows apps load it, so a person
  can choose it as the terminal font.

The fonts are licensed under the SIL Open Font License 1.1 (`OFL.txt`). The Nerd Fonts icons in
Kodosi NF Mono come with the MIT license of Nerd Fonts (`NerdFonts-MIT.txt`).
