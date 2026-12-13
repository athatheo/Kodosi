import { use, useMemo } from "react";

import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { rule } from "../../parts/rows";
import { Stage } from "../stage";
import type { Page } from "./props";

// A suspended render must see the same import on retry. Most pages never
// display rich text and can open without the HTML sanitizer.
let renderer: Promise<typeof import("../sanitize-terms")> | undefined;

function loadTerms() {
  renderer ??= import("../sanitize-terms");
  return renderer;
}

export function useTerms(text: string) {
  const module = text ? use(loadTerms()) : undefined;
  return useMemo(() => module?.sanitizeTerms(text), [module, text]);
}

export function Terms({ kcContext, i18n }: Page<"terms.ftl">) {
  const { url } = kcContext;
  const { msgStr } = i18n;
  const terms = useTerms(msgStr("termsText").trim());
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsTermsTitle")}
      quiet={kcContext.message?.type === "warning"}
      wide
    >
      {terms?.html && (
        <div
          className="prose-terms max-h-[42vh] overflow-y-auto px-5 py-5 text-[14.5px]"
          dangerouslySetInnerHTML={{ __html: terms.html }}
        />
      )}
      <form
        action={url.loginAction}
        method="post"
        className={cn("flex justify-end gap-2 p-3", terms?.html && rule)}
      >
        <button
          type="submit"
          name="cancel"
          id="kc-decline"
          value="true"
          className={buttonClass({ variant: "ghost" })}
        >
          {msgStr("kdsDecline")}
        </button>
        <button
          type="submit"
          name="accept"
          id="kc-accept"
          value="true"
          className={buttonClass({ variant: "primary", className: "px-6" })}
        >
          {msgStr("kdsAccept")}
        </button>
      </form>
    </Stage>
  );
}
