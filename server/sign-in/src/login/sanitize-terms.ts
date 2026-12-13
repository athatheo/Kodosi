import { kcSanitize } from "keycloakify/lib/kcSanitize";

const LINK_SCHEMES = new Set(["http:", "https:", "mailto:"]);

function schemeOf(href: string): string {
  try {
    return new URL(href, location.href).protocol;
  } catch {
    return "";
  }
}

export function sanitizeTerms(html: string) {
  const page = new DOMParser().parseFromString(kcSanitize(html), "text/html");
  for (const link of page.querySelectorAll("a[href]")) {
    if (!LINK_SCHEMES.has(schemeOf(link.getAttribute("href") ?? ""))) {
      link.replaceWith(...link.childNodes);
      continue;
    }
    link.setAttribute("target", "_blank");
    link.setAttribute("rel", "noreferrer");
  }
  return { html: page.body.innerHTML, short: (page.body.textContent ?? "").length <= 120 };
}
