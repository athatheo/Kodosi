import "./styles.css";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { loadWords, wordsOf } from "./account/words";
import { Unavailable, Waiting } from "./frame/opening";
import KcPage from "./login/KcPage";

const root = createRoot(document.getElementById("root") as HTMLElement);
const kcContext = window.kcContext;

if (kcContext?.themeType === "login") {
  root.render(
    <StrictMode>
      <KcPage kcContext={kcContext} />
    </StrictMode>,
  );
} else if (kcContext) {
  const AGAIN = "kodosi.again";
  root.render(<Waiting />);
  void Promise.all([import("./account/KcPage"), loadWords(kcContext.locale)]).then(
    ([{ default: AccountPage }]) => {
      try {
        sessionStorage.removeItem(AGAIN);
      } catch {}
      root.render(
        <StrictMode>
          <AccountPage kcContext={kcContext} />
        </StrictMode>,
      );
    },
    () => {
      try {
        if (!sessionStorage.getItem(AGAIN)) {
          sessionStorage.setItem(AGAIN, "1");
          location.reload();
          return;
        }
      } catch {}
      const { say } = wordsOf(kcContext);
      root.render(<Unavailable problem={say("unreachable")} action={say("tryAgain")} />);
    },
  );
} else if (import.meta.env.DEV) {
  void Promise.all([
    import("./dev/gallery"),
    loadWords(new URLSearchParams(location.search).get("lang") ?? "en"),
  ]).then(([{ Gallery }]) => root.render(<Gallery />));
}
