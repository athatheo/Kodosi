import { lazy } from "react";

import { Opening } from "../frame/opening";
import { type I18n, useI18n } from "./i18n";
import type { KcContext } from "./KcContext";
import { CheckPage } from "./pages/check";
import { LinkAccount, ReplaceLink, Ways } from "./pages/choices";
import { ConfigTotp, Otp, RecoveryConfig, RecoveryInput } from "./pages/codes";
import { DeviceCode, Grant } from "./pages/device";
import { NewEmail, Register, ReviewProfile, Welcome } from "./pages/join";
import { Email, MailCode } from "./pages/mail";
import { DeleteAccount, Expired, Failure, Info, RemoveWay, SignOut } from "./pages/notices";
import { NewPasskey, Passkey, PasskeyFailed } from "./pages/passkey";
import { ResetPassword, UpdatePassword } from "./pages/password";
import { Login, LoginPassword, LoginUsername, PasskeyAtName } from "./pages/sign-in";
import { Terms } from "./pages/terms";

const Other = lazy(() => import("./pages/other"));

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
    case "register.ftl":
      return <Register kcContext={kcContext} i18n={i18n} />;
    case "login-update-profile.ftl":
      return <Welcome kcContext={kcContext} i18n={i18n} />;
    case "idp-review-user-profile.ftl":
      return <ReviewProfile kcContext={kcContext} i18n={i18n} />;
    case "update-email.ftl":
      return <NewEmail kcContext={kcContext} i18n={i18n} />;
    case "login-reset-password.ftl":
      return <ResetPassword kcContext={kcContext} i18n={i18n} />;
    case "login-update-password.ftl":
      return <UpdatePassword kcContext={kcContext} i18n={i18n} />;
    case "kodosi-email.ftl":
      return <Email kcContext={kcContext} i18n={i18n} />;
    case "kodosi-code.ftl":
      return <MailCode kcContext={kcContext} i18n={i18n} />;
    case "login-otp.ftl":
      return <Otp kcContext={kcContext} i18n={i18n} />;
    case "login-config-totp.ftl":
      return <ConfigTotp kcContext={kcContext} i18n={i18n} />;
    case "login-recovery-authn-code-input.ftl":
      return <RecoveryInput kcContext={kcContext} i18n={i18n} />;
    case "login-recovery-authn-code-config.ftl":
      return <RecoveryConfig kcContext={kcContext} i18n={i18n} />;
    case "webauthn-authenticate.ftl":
      return <Passkey kcContext={kcContext} i18n={i18n} />;
    case "login-passkeys-conditional-authenticate.ftl":
      return <PasskeyAtName kcContext={kcContext} i18n={i18n} />;
    case "webauthn-register.ftl":
      return <NewPasskey kcContext={kcContext} i18n={i18n} />;
    case "webauthn-error.ftl":
      return <PasskeyFailed kcContext={kcContext} i18n={i18n} />;
    case "select-authenticator.ftl":
      return <Ways kcContext={kcContext} i18n={i18n} />;
    case "login-idp-link-confirm.ftl":
      return <LinkAccount kcContext={kcContext} i18n={i18n} />;
    case "login-idp-link-confirm-override.ftl":
      return <ReplaceLink kcContext={kcContext} i18n={i18n} />;
    case "info.ftl":
      return <Info kcContext={kcContext} i18n={i18n} />;
    case "error.ftl":
      return <Failure kcContext={kcContext} i18n={i18n} />;
    case "login-page-expired.ftl":
      return <Expired kcContext={kcContext} i18n={i18n} />;
    case "logout-confirm.ftl":
      return <SignOut kcContext={kcContext} i18n={i18n} />;
    case "delete-credential.ftl":
      return <RemoveWay kcContext={kcContext} i18n={i18n} />;
    case "delete-account-confirm.ftl":
      return <DeleteAccount kcContext={kcContext} i18n={i18n} />;
    case "turnstile-form.ftl":
    case "turnstile-registration-form.ftl":
      return <CheckPage kcContext={kcContext} i18n={i18n} />;
    case "terms.ftl":
      return <Terms kcContext={kcContext} i18n={i18n} />;
    default:
      return <Other kcContext={kcContext} i18n={i18n} />;
  }
}
