# Kodosi fonts

Both fonts carry the Kodosi icons of `clients/assets/icons/svg` in the Private Use Area, from U+E400, with
the same code point for each icon. Changes to icons require a rebuild of both fonts. A program
outside this repository uses fontTools to rebuild them from `clients/assets/icons/svg`. It keeps
each icon's code point and gives a new icon the first free one. Commit the new fonts. Run the
Apple apps' `generate-icons.py` to copy Kodosi NF into them. The Mac and iPhone checks fail
until that copy matches.

- `KodosiNF-{Regular,Medium,SemiBold,Bold,Heavy}.otf` is Kodosi NF, the Kodosi font: Latin and
  Greek letters with the accents of the apps' languages, figures, punctuation and signs, drawn from
  the wordmark and the logo's K. Heavy is the weight of the wordmark. The apps set people's
  initials in Kodosi NF, and the app's text in all five weights when a person picks Kodosi as the
  app font. Kodosi NF has no Japanese, Korean or Chinese letters. The system uses its own fonts
  to draw the forms readers expect in each language.
- `KodosiNFMono-*.ttf` is Kodosi NF Mono, a terminal font: JetBrains Mono as patched by Nerd Fonts
  3.2.1, with the Kodosi icons added. Like the Nerd icons, a Kodosi icon is two cells wide on a
  one-cell advance, so a space must follow it. The Mac, Linux and Windows apps load it, so a person
  can choose it as the terminal font.

The fonts are licensed under the SIL Open Font License 1.1 (`OFL.txt`). The Nerd Fonts icons in
Kodosi NF Mono come with the MIT license of Nerd Fonts (`NerdFonts-MIT.txt`).
