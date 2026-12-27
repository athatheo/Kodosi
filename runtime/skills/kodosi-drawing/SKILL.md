---
name: kodosi-drawing
description: "Sketch with code on the same paper as someone's handwriting in Kodosi Notes. Use for drawings, diagrams, illustrated notes, worksheets and revisions to an existing sketch."
---

# Draw for Notes

Draw with code. The person writes on the same paper, over or around your lines. Notes keeps
your vector paths separate from their handwriting. Do not generate an image for a sketch.
Use an ordinary image only for a photo or other picture the person wants to place as-is.
If the request includes handwriting, read it as instructions or a reference. Only the ink
the person included is visible to you. Ask about unclear marks rather than guessing.

## Use the pencil

In a scratch folder run `kodosi skill pencil > pencil.ts` or use this skill's `assets/pencil.ts`.
Write a small program alongside it and run it with Bun or a Node version that runs TypeScript.
For example, a gable with timber cladding:

```ts
import { writeFileSync } from "node:fs";
import { pencil } from "./pencil.ts";

const { line, polygon, path, random, svg } = pencil(540);
polygon([[145, 410], [145, 220], [340, 75], [535, 220], [535, 410]], "#f8f3e8", 2.6);
for (let x = 155; x < 535; x += 12) {
  const top = 78 + Math.abs(x - 340) * 0.74;
  line([x, top], [x, 408], 0.9, "#958477", 0.55);
}
polygon([[255, 410], [255, 220], [425, 220], [425, 410]], "#ccdade", 3);
line([340, 220], [340, 410], 3);
path("M120 232L340 63L560 232", 4);
for (let i = 0; i < 24; i++) {
  const x = 100 + random() * 470;
  line([x, 415], [x + 28, 420 + random() * 6], 0.8, "#918d7e");
}
writeFileSync("Garden studio.ink.svg", svg());
```

- The paper is 1000 units wide. `pencil(height, seed)` defaults to 640 and 4591. Keep the
  coordinate system and seed stable across revisions. Keep the program for follow-up edits.
- `line(from, to, width, color, roughness)` bends slightly by default; use 0 roughness for
  straight edges. `polygon(points, fill, width, color)` closes the outline. `path(d, width,
  color, fill)` takes SVG path commands starting with `M`, including `L`, `Q`, `C` and `Z`.
  Colors are `#rrggbb`; a width of 0 gives a wash with no outline.
- Decide where the person will write before you draw. For a study sketch, put the subject
  off center and leave a generous clear margin for arrows and labels. For a worksheet, leave
  at least 60 units between writing lines. Leave the answers out.
- For a field sketch, block in the large planes first. Draw the silhouette with a rounded
  3-unit stroke, details with 1.5-unit strokes. Bow long edges slightly with `Q`, let a few
  corners overshoot, and hatch only the shadow sides. Use one muted wash behind the linework.
  For a technical diagram keep edges straight and labels short and legible.
- Leave the ground transparent so the paper shows through. Use enough contrast for grayscale.
  For handwritten labels, draw the letters as paths. Do not add HTML, scripts or fonts.

## Hand it over

Run `kodosi show "Garden studio.ink.svg"` with your output's actual name. Keep the `.ink.svg`
ending and the pencil's exact output: it doubles as the preview and the vector data. Keep it
under 160 KiB, with room in the note for handwriting. A few hundred well-placed marks usually
read better than thousands of tiny ones. Show only material intended for that conversation.

When the question came from a note, that is all: your last message and the sketch go below the
person's writing, so keep that message short and plain. In any other conversation showing the drawing
does not insert it. The person adds it with **Add from the canvas** in the **More** menu of a note.
For revisions change the program, show the same file again and have them choose **Replace sketch**
beside it. Only your paths change. Their ink stays. An ordinary image goes in as a picture they can
draw on.

Do not read or write the private notebook store.
