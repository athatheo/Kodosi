import de from "./de.json";
import el from "./el.json";
import es from "./es.json";
import fr from "./fr.json";
import it from "./it.json";
import ja from "./ja.json";
import ko from "./ko.json";
import zhHans from "./zh-Hans.json";

type Table = Readonly<Record<string, string>>;

/** Every language is in the bundle, so that the page starts without waiting for its words. */
const TABLES: Readonly<Record<string, Table>> = { de, el, es, fr, it, ja, ko, "zh-Hans": zhHans };

let shown = "en";
let table: Table = {};

export function useLanguage(language: string | undefined): void {
  const found = language ? TABLES[language] : undefined;
  table = found ?? {};
  shown = found && language ? language : "en";
}

export function language(): string {
  return shown;
}

export function say(words: string, values?: Readonly<Record<string, string | number>>): string {
  const text = table[words] ?? words;
  if (!values) return text;
  return text.replace(/\{(\w+)\}/g, (all, name: string) => String(values[name] ?? all));
}
