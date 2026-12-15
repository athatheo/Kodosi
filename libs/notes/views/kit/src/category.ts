import { MOST_CATEGORY_CHARS } from "@notes/contract";
import { say } from "@notes/words";
import { button, composingKey, make } from "./dom";

export function categoryForm(add: (name: string) => void): HTMLElement {
  const form = make("div", "cat-add-row");
  const input = document.createElement("input");
  input.type = "text";
  input.className = "cat-add-input";
  input.placeholder = say("New category…");
  input.maxLength = MOST_CATEGORY_CHARS;
  const submit = () => {
    const name = input.value.trim();
    if (name) add(name);
  };
  input.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || composingKey(event)) return;
    event.preventDefault();
    submit();
  });
  const addBtn = button("cat-add-submit", say("Add"));
  addBtn.addEventListener("click", submit);
  form.append(input, addBtn);
  return form;
}
