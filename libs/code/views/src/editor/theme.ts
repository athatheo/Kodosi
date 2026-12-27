import { i18n, registerCustomTheme } from "@pierre/diffs";
import { messages, useLanguage } from "../words";

// Pierre takes literal colors for both appearances at registration time.
const palette = {
  light: {
    ink: "#25160e",
    bg: "#faf6ee",
    accent: "#b05320",
    created: "#2f7d54",
    deleted: "#b23a32",
    keyword: "#913764",
    name: "#246683",
    constant: "#66509d",
    string: "#4e702d",
    comment: "#7c6556",
  },
  dark: {
    ink: "#f1e9e3",
    bg: "#15110f",
    accent: "#db8a62",
    created: "#7dbb99",
    deleted: "#e77a75",
    keyword: "#dc9dbd",
    name: "#8ab7ce",
    constant: "#b8ade3",
    string: "#a8c397",
    comment: "#988578",
  },
};
export const themes = { light: "code-light", dark: "code-dark" };
// The height of a row of code, in whole pixels. Pierre lays out the rows it
// has not drawn by this number, so the page draws them with it too.
export let row = 22;
export function rescale(scale: number) {
  row = Math.round(22 * scale);
  document.documentElement.style.setProperty("--scale", String(scale));
  document.documentElement.style.setProperty("--row", `${row}px`);
}
export function configure(language: string, scale: number) {
  document.documentElement.lang = language;
  useLanguage(language);
  rescale(scale);
  for (const [index, face] of ["Regular", "Medium", "SemiBold", "Bold", "Heavy"].entries()) {
    document.fonts.add(
      new FontFace("App UI", `url(fonts/${face}.otf)`, {
        weight: String(400 + index * 100),
        display: "swap",
      }),
    );
  }
  i18n.set({ locale: language, messages: messages() });
  for (const appearance of ["light", "dark"] as const) {
    const { ink, bg, accent, created, deleted, keyword, name, constant, string, comment } =
      palette[appearance];
    const syntax = Object.fromEntries(
      Object.entries({
        keyword,
        operator: ink,
        function: name,
        property: ink,
        type: name,
        constructor: name,
        number: constant,
        constant,
        string,
        comment,
        variable: ink,
      }).map(([key, color]) => [key, { color }]),
    );
    const themeName = themes[appearance];
    registerCustomTheme(
      themeName,
      async () => ({
        default: {
          name: themeName,
          appearance,
          style: {
            syntax,
            text: ink,
            background: bg,
            "editor.foreground": ink,
            "editor.background": bg,
            created,
            deleted,
            modified: accent,
            players: [{ cursor: accent, selection: accent + "44" }],
          },
        },
      }),
      "zed",
    );
  }
}
