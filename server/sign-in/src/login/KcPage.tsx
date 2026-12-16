import { lazy } from "react";

import { Opening } from "../frame/opening";
import { type I18n, useI18n } from "./i18n";
import type { KcContext } from "./KcContext";
import { DeviceCode, Grant } from "./pages/device";
import { NewPasskey, Passkey, PasskeyFailed } from "./pages/passkey";
import { Login, LoginPassword, LoginUsername, PasskeyAtName } from "./pages/sign-in";

const AccountActions = lazy(() => import("./AccountActions"));

export default function KcPage({ kcContext }: { kcContext: KcContext }) {
  const { i18n } = useI18n({ kcContext });
  return (
    <Opening
      problem={i18n.msgStr("kdsErrorTitle")}
      action={i18n.msgStr("kdsBackToSignIn")}
      href={kcContext.url.loginRestartFlowUrl || kcContext.url.loginUrl}
    >
      <Route kcContext={kcContext} i18n={i18n} />
    </Opening>
  );
}

function Route({ kcContext, i18n }: { kcContext: KcContext; i18n: I18n }) {
  switch (kcContext.pageId) {
    case "login.ftl":
      return <Login kcContext={kcContext} i18n={i18n} />;
    case "login-username.ftl":
      return <LoginUsername kcContext={kcContext} i18n={i18n} />;
    case "login-password.ftl":
      return <LoginPassword kcContext={kcContext} i18n={i18n} />;
    case "login-oauth2-device-verify-user-code.ftl":
      return <DeviceCode kcContext={kcContext} i18n={i18n} />;
    case "login-oauth-grant.ftl":
      return <Grant kcContext={kcContext} i18n={i18n} />;
    case "webauthn-authenticate.ftl":
      return <Passkey kcContext={kcContext} i18n={i18n} />;
    case "login-passkeys-conditional-authenticate.ftl":
      return <PasskeyAtName kcContext={kcContext} i18n={i18n} />;
    case "webauthn-register.ftl":
      return <NewPasskey kcContext={kcContext} i18n={i18n} />;
    case "webauthn-error.ftl":
      return <PasskeyFailed kcContext={kcContext} i18n={i18n} />;
    default:
      return <AccountActions kcContext={kcContext} i18n={i18n} />;
  }
}
