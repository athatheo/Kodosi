import { useScript as usePasskeyFill } from "keycloakify/login/pages/Login.useScript";
import { useScript as usePasskeyAtName } from "keycloakify/login/pages/LoginPasskeysConditionalAuthenticate.useScript";
import { useScript as usePasskeyFillAtPassword } from "keycloakify/login/pages/LoginPassword.useScript";
import { useScript as usePasskeyFillAtName } from "keycloakify/login/pages/LoginUsername.useScript";
import { FingerprintPattern } from "lucide-react";
import { useState } from "react";

import { BrandMark } from "../../parts/brands";
import { buttonClass } from "../../parts/button";
import { CodeTiles } from "../../parts/code";
import { Go, PasswordRow, SwitchRow, TextRow } from "../../parts/rows";
import { Note, QuietLink, Way } from "../../parts/text";
import { heldCode } from "../device";
import { type I18n, isMessage, nameLabel } from "../i18n";
import { Stage } from "../stage";
import { keepWay, lastWay } from "../ways";
import { PASSKEY_BUTTON, PasskeyForms } from "./passkey";
import type { Page } from "./props";

const PASSKEY_PROBLEMS = [
  "webauthn-error-api-get",
  "webauthn-error-auth-verification",
  "webauthn-error-different-user",
  "webauthn-error-user-not-found",
];

function passkeyProblem(
  kcContext: { message?: { summary: string; type: string } | undefined },
  i18n: I18n,
): string | undefined {
  const said = kcContext.message;
  return said?.type === "error" &&
    PASSKEY_PROBLEMS.some((key) => isMessage(i18n, said.summary, key))
    ? said.summary
    : undefined;
}

type Provider = { alias: string; loginUrl: string; displayName: string; providerId?: string };

function OtherWays({
  i18n,
  forgot,
  passkey,
  problem,
  providers,
  register,
}: {
  i18n: I18n;
  forgot?: string | undefined;
  passkey: boolean;
  problem?: string | undefined;
  providers?: Provider[] | undefined;
  register?: string | undefined;
}) {
  const { msgStr } = i18n;
  const [last] = useState(lastWay);
  const sorted = (providers ?? []).toSorted(
    (a, b) => Number(b.alias === last) - Number(a.alias === last),
  );
  return (
    <>
      {forgot && <QuietLink href={forgot}>{msgStr("kdsForgot")}</QuietLink>}
      {(passkey || sorted.length > 0) && (
        <div className="mt-2 flex w-full flex-col gap-2">
          {passkey && (
            <Way
              id={PASSKEY_BUTTON}
              icon={<FingerprintPattern />}
              onClick={() => keepWay(null)}
              aria-describedby={problem ? "passkey-note" : undefined}
            >
              {msgStr("kdsPasskeySignIn")}
            </Way>
          )}
          <div aria-live="polite">
            {passkey && problem && <Note tone="danger" text={problem} id="passkey-note" />}
          </div>
          {sorted.length > 0 && (
            <div className="grid grid-cols-[repeat(auto-fit,minmax(104px,1fr))] gap-2">
              {sorted.map((provider) => (
                <Way
                  key={provider.alias}
                  id={`social-${provider.alias}`}
                  href={provider.loginUrl}
                  aria-label={msgStr("kdsContinueWith", provider.displayName)}
                  icon={<BrandMark {...provider} />}
                  mark={provider.alias === last ? msgStr("kdsLastUsed") : undefined}
                  onClick={() => keepWay(provider.alias)}
                >
                  {provider.displayName}
                </Way>
              ))}
            </div>
          )}
        </div>
      )}
      {register && (
        <p className="mt-3 text-footnote text-ink-muted">
          {msgStr("kdsNewHere")} <QuietLink href={register}>{msgStr("kdsMakeAccount")}</QuietLink>
        </p>
      )}
    </>
  );
}

export function Login(props: Page<"login.ftl">) {
  usePasskeyFill({ webAuthnButtonId: PASSKEY_BUTTON, ...props });
  return <SignIn {...props} />;
}

export function LoginUsername(props: Page<"login-username.ftl">) {
  usePasskeyFillAtName({ webAuthnButtonId: PASSKEY_BUTTON, ...props });
  return <SignIn {...props} />;
}

export function LoginPassword(props: Page<"login-password.ftl">) {
  usePasskeyFillAtPassword({ webAuthnButtonId: PASSKEY_BUTTON, ...props });
  return <SignIn {...props} />;
}

export function PasskeyAtName(props: Page<"login-passkeys-conditional-authenticate.ftl">) {
  usePasskeyAtName({ authButtonId: PASSKEY_BUTTON, ...props });
  return <SignIn {...props} />;
}

function SignIn({
  kcContext,
  i18n,
}: Page<
  | "login.ftl"
  | "login-username.ftl"
  | "login-password.ftl"
  | "login-passkeys-conditional-authenticate.ftl"
>) {
  const { messagesPerField, url } = kcContext;
  const { msgStr } = i18n;
  const name = kcContext.pageId === "login-password.ftl" ? undefined : kcContext;
  const options = name?.pageId === "login-passkeys-conditional-authenticate.ftl" ? undefined : name;
  const password =
    kcContext.pageId === "login.ftl" || kcContext.pageId === "login-password.ftl"
      ? kcContext
      : undefined;
  const showName = name && !name.usernameHidden;
  const fields: [string, ...string[]] = !name
    ? ["password"]
    : password
      ? ["username", "password"]
      : ["username"];
  const wrong = messagesPerField.existsError(...fields);
  const passkey =
    kcContext.pageId === "login-passkeys-conditional-authenticate.ftl" ||
    kcContext.enableWebAuthnConditionalUI === true;
  const note = passkey ? passkeyProblem(kcContext, i18n) : undefined;
  const client = kcContext.client as typeof kcContext.client | undefined;
  const app = client?.attributes["oauth2.device.authorization.grant.enabled"] === "true";
  const code = app ? heldCode() : null;
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsSignIn")}
      lead={code && <CodeTiles small code={code} label={msgStr("kdsCodeFromApp")} />}
      wrong={wrong}
      problem={wrong ? messagesPerField.getFirstError(...fields) : undefined}
      quiet={wrong || !!note}
      below={
        <OtherWays
          i18n={i18n}
          forgot={
            password?.realm.resetPasswordAllowed ? password.url.loginResetCredentialsUrl : undefined
          }
          passkey={passkey}
          problem={note}
          providers={options?.social?.providers}
          register={
            options?.realm.password &&
            options.realm.registrationAllowed &&
            !options.registrationDisabled
              ? options.url.registrationUrl
              : undefined
          }
        />
      }
    >
      {(!name || name.realm.password) && (
        <form
          id="kc-form-login"
          action={url.loginAction}
          method="post"
          noValidate
          onSubmit={() => keepWay(null)}
        >
          {showName && (
            <TextRow
              id="username"
              name="username"
              label={options ? nameLabel(i18n, options.realm) : msgStr("kdsUsernameOrEmail")}
              defaultValue={name.login.username ?? ""}
              autoFocus={!password || !name.login.username}
              autoComplete={passkey ? "username webauthn" : "username"}
              autoCapitalize="none"
              spellCheck={false}
              required
              aria-invalid={wrong}
              end={!password && <Go label={msgStr("kdsContinue")} name="login" id="kc-login" />}
            />
          )}
          {password && (
            <PasswordRow
              id="password"
              name="password"
              label={msgStr("kdsPassword")}
              autoComplete="current-password"
              autoFocus={!showName || !!name.login.username}
              required
              aria-invalid={wrong}
              show={msgStr("kdsShowPassword")}
              hide={msgStr("kdsHidePassword")}
              capsLock={msgStr("kdsCapsLock")}
              end={<Go label={msgStr("kdsSignIn")} name="login" id="kc-login" />}
            />
          )}
          {!showName && !password && (
            <div className="p-3">
              <button
                type="submit"
                name="login"
                id="kc-login"
                className={buttonClass({ variant: "primary", size: "lg", className: "w-full" })}
              >
                {msgStr("kdsContinue")}
              </button>
            </div>
          )}
          {showName && options?.realm.rememberMe && (
            <SwitchRow
              id="rememberMe"
              name="rememberMe"
              label={msgStr("kdsKeepSignedIn")}
              defaultChecked={!!options.login.rememberMe}
            />
          )}
          {kcContext.pageId === "login.ftl" && (
            <input
              type="hidden"
              id="id-hidden-input"
              name="credentialId"
              value={kcContext.auth.selectedCredential}
            />
          )}
        </form>
      )}
      {passkey && (
        <PasskeyForms
          action={url.loginAction}
          known={kcContext.authenticators?.authenticators.map((one) => one.credentialId)}
        />
      )}
    </Stage>
  );
}
