import { useScript as usePasskeyFill } from "keycloakify/login/pages/Login.useScript";
import { useScript as usePasskeyFillAtPassword } from "keycloakify/login/pages/LoginPassword.useScript";
import { useScript as usePasskeyFillAtName } from "keycloakify/login/pages/LoginUsername.useScript";
import { FingerprintPattern } from "lucide-react";
import { type ReactNode, useState } from "react";

import { BrandMark } from "../../parts/brands";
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
  onPasskey,
}: {
  i18n: I18n;
  forgot?: string | undefined;
  passkey: boolean;
  problem?: string | undefined;
  providers?: Provider[] | undefined;
  register?: string | undefined;
  onPasskey: () => void;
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
              icon={<FingerprintPattern aria-hidden />}
              onClick={onPasskey}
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

function Frame({
  kcContext,
  i18n,
  wrong,
  problem,
  below,
  children,
}: Page<"login.ftl" | "login-username.ftl" | "login-password.ftl"> & {
  wrong: boolean;
  problem: string | undefined;
  below: ReactNode;
  children: ReactNode;
}) {
  const { msgStr } = i18n;
  const client = kcContext.client as typeof kcContext.client | undefined;
  // Only show a stored device code for device-grant clients, not when the same tab later signs
  // into the account console.
  const app = client?.attributes["oauth2.device.authorization.grant.enabled"] === "true";
  const code = app ? heldCode() : null;
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsSignIn")}
      lead={code && <CodeTiles small code={code} label={msgStr("kdsCodeFromApp")} />}
      wrong={wrong}
      problem={problem}
      quiet={wrong || !!passkeyProblem(kcContext, i18n)}
      below={below}
    >
      {children}
    </Stage>
  );
}

export function Login({ kcContext, i18n }: Page<"login.ftl">) {
  const { realm, url, login, usernameHidden, auth, messagesPerField, social } = kcContext;
  const { msgStr } = i18n;
  const passkey = kcContext.enableWebAuthnConditionalUI === true;
  usePasskeyFill({ webAuthnButtonId: PASSKEY_BUTTON, kcContext, i18n });
  const wrong = messagesPerField.existsError("username", "password");

  return (
    <Frame
      kcContext={kcContext}
      i18n={i18n}
      wrong={wrong}
      problem={wrong ? messagesPerField.getFirstError("username", "password") : undefined}
      below={
        <OtherWays
          i18n={i18n}
          forgot={realm.resetPasswordAllowed ? url.loginResetCredentialsUrl : undefined}
          passkey={passkey}
          problem={passkeyProblem(kcContext, i18n)}
          providers={social?.providers}
          register={
            realm.password && realm.registrationAllowed && !kcContext.registrationDisabled
              ? url.registrationUrl
              : undefined
          }
          onPasskey={() => keepWay(null)}
        />
      }
    >
      {realm.password && (
        <form
          id="kc-form-login"
          action={url.loginAction}
          method="post"
          noValidate
          onSubmit={() => keepWay(null)}
        >
          {!usernameHidden && (
            <TextRow
              id="username"
              name="username"
              label={nameLabel(i18n, realm)}
              defaultValue={login.username ?? ""}
              autoFocus={!login.username}
              autoComplete={passkey ? "username webauthn" : "username"}
              autoCapitalize="none"
              spellCheck={false}
              required
              aria-invalid={wrong}
            />
          )}
          <PasswordRow
            id="password"
            name="password"
            label={msgStr("kdsPassword")}
            autoComplete="current-password"
            autoFocus={!!login.username || !!usernameHidden}
            required
            aria-invalid={wrong}
            show={msgStr("kdsShowPassword")}
            hide={msgStr("kdsHidePassword")}
            capsLock={msgStr("kdsCapsLock")}
            end={<Go label={msgStr("kdsSignIn")} name="login" id="kc-login" />}
          />
          {realm.rememberMe && !usernameHidden && (
            <SwitchRow
              id="rememberMe"
              name="rememberMe"
              label={msgStr("kdsKeepSignedIn")}
              defaultChecked={!!login.rememberMe}
            />
          )}
          <input
            type="hidden"
            id="id-hidden-input"
            name="credentialId"
            value={auth.selectedCredential}
          />
        </form>
      )}
      {passkey && (
        <PasskeyForms
          action={url.loginAction}
          known={kcContext.authenticators?.authenticators.map((one) => one.credentialId)}
        />
      )}
    </Frame>
  );
}

export function LoginUsername({ kcContext, i18n }: Page<"login-username.ftl">) {
  const { realm, url, login, usernameHidden, messagesPerField, social } = kcContext;
  const { msgStr } = i18n;
  const passkey = kcContext.enableWebAuthnConditionalUI === true;
  usePasskeyFillAtName({ webAuthnButtonId: PASSKEY_BUTTON, kcContext, i18n });
  const wrong = messagesPerField.existsError("username");

  return (
    <Frame
      kcContext={kcContext}
      i18n={i18n}
      wrong={wrong}
      problem={wrong ? messagesPerField.getFirstError("username") : undefined}
      below={
        <OtherWays
          i18n={i18n}
          passkey={passkey}
          problem={passkeyProblem(kcContext, i18n)}
          providers={social?.providers}
          register={
            realm.password && realm.registrationAllowed && !kcContext.registrationDisabled
              ? url.registrationUrl
              : undefined
          }
          onPasskey={() => keepWay(null)}
        />
      }
    >
      {realm.password && (
        <form
          id="kc-form-login"
          action={url.loginAction}
          method="post"
          noValidate
          onSubmit={() => keepWay(null)}
        >
          {!usernameHidden && (
            <TextRow
              id="username"
              name="username"
              label={nameLabel(i18n, realm)}
              defaultValue={login.username ?? ""}
              autoFocus
              autoComplete={passkey ? "username webauthn" : "username"}
              autoCapitalize="none"
              spellCheck={false}
              required
              aria-invalid={wrong}
              end={<Go label={msgStr("kdsContinue")} name="login" id="kc-login" />}
            />
          )}
          {realm.rememberMe && !usernameHidden && (
            <SwitchRow
              id="rememberMe"
              name="rememberMe"
              label={msgStr("kdsKeepSignedIn")}
              defaultChecked={!!login.rememberMe}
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
    </Frame>
  );
}

export function LoginPassword({ kcContext, i18n }: Page<"login-password.ftl">) {
  const { realm, url, messagesPerField } = kcContext;
  const { msgStr } = i18n;
  const passkey = kcContext.enableWebAuthnConditionalUI === true;
  usePasskeyFillAtPassword({ webAuthnButtonId: PASSKEY_BUTTON, kcContext, i18n });
  const wrong = messagesPerField.existsError("password");

  return (
    <Frame
      kcContext={kcContext}
      i18n={i18n}
      wrong={wrong}
      problem={wrong ? messagesPerField.get("password") : undefined}
      below={
        <OtherWays
          i18n={i18n}
          forgot={realm.resetPasswordAllowed ? url.loginResetCredentialsUrl : undefined}
          passkey={passkey}
          problem={passkeyProblem(kcContext, i18n)}
          onPasskey={() => keepWay(null)}
        />
      }
    >
      <form id="kc-form-login" action={url.loginAction} method="post" noValidate>
        <PasswordRow
          id="password"
          name="password"
          label={msgStr("kdsPassword")}
          autoComplete="current-password"
          autoFocus
          required
          aria-invalid={wrong}
          show={msgStr("kdsShowPassword")}
          hide={msgStr("kdsHidePassword")}
          capsLock={msgStr("kdsCapsLock")}
          end={<Go label={msgStr("kdsSignIn")} name="login" id="kc-login" />}
        />
      </form>
      {passkey && (
        <PasskeyForms
          action={url.loginAction}
          known={kcContext.authenticators?.authenticators.map((one) => one.credentialId)}
        />
      )}
    </Frame>
  );
}
