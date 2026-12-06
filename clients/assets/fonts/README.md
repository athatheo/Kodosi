# Kodosi fonts

Both fonts carry the Kodosi icons of `clients/assets/icons/svg` in the Private Use Area, from U+E400, with
the same code point for each icon. The fonts do not follow a change of an icon by themselves. A
program outside this repository, which needs fontTools, builds both fonts again from
`clients/assets/icons/svg`: it keeps each icon's code point and gives a new icon the first free one. Commit
the new fonts, then run the Apple apps' `generate-icons.py`, which copies Kodosi NF into them; the
Mac and iPhone checks fail until that copy matches.

- `KodosiNF-{Regular,Medium,SemiBold,Bold,Heavy}.otf` is Kodosi NF, the Kodosi font: Latin and
  Greek letters with the accents of the apps' languages, figures, punctuation and signs, drawn from
  the wordmark and the logo's K. Heavy is the weight of the wordmark. The apps set people's
  initials in Kodosi NF, and the app's text in all five weights when a person picks Kodosi as the
  app font. It has no Japanese, Korean or Chinese letters: the system draws them in its own fonts,
  which give each of these languages the forms that its readers expect.
- `KodosiNFMono-*.ttf` is Kodosi NF Mono, a terminal font: JetBrains Mono as patched by Nerd Fonts
  3.2.1, with the Kodosi icons added. Like the Nerd icons, a Kodosi icon is two cells wide on a
  one-cell advance, so a space must follow it. The Mac, Linux and Windows apps load it, so a person
  can choose it as the terminal font.

The fonts are licensed under the SIL Open Font License 1.1 (`OFL.txt`). The Nerd Fonts icons in
Kodosi NF Mono come with the MIT license of Nerd Fonts (`NerdFonts-MIT.txt`).
