import { expect, test } from "bun:test";
import { parse, print } from "./lines";

const page = "Finish the total\n[ ] Ask Leo\n[x] Fix it\n![](ink:a1)\nA thought";

test("a page comes back from its lines as it was", () => {
  expect(print(parse(page))).toBe(page);
  expect(parse("")).toEqual([{ kind: "text", text: "" }]);
});
