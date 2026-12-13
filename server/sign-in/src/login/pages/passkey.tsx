import { useScript as usePasskeyAtName } from "keycloakify/login/pages/LoginPasskeysConditionalAuthenticate.useScript";
import { useScript as usePasskey } from "keycloakify/login/pages/WebauthnAuthenticate.useScript";
import { useScript as useNewPasskey } from "keycloakify/login/pages/WebauthnRegister.useScript";
import { FingerprintPattern, RotateCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { buttonClass } from "../../parts/button";
import { ActionRow, Go, SignOutOthers, TextRow } from "../../parts/rows";
import { quietLink, Way } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { Stage } from "../stage";
import type { Page } from "./props";

export const PASSKEY_BUTTON = "authenticateWebAuthnButton";

export function PasskeyForms({ action, known }: { action: string; known?: string[] | undefined }) {
  return (
    <>
      <form id="webauth" action={action} method="post" hidden>
        <input type="hidden" id="clientDataJSON" name="clientDataJSON" />
        <input type="hidden" id="authenticatorData" name="authenticatorData" />
        <input type="hidden" id="signature" name="signature" />
        <input type="hidden" id="credentialId" name="credentialId" />
        <input type="hidden" id="userHandle" name="userHandle" />
        <input type="hidden" id="error" name="error" />
      </form>
      {!!known?.length && (
        <form id="authn_select" hidden>
          {known.map((id) => (
            <input key={id} type="hidden" name="authn_use_chk" readOnly value={id} />
          ))}
        </form>
      )}
    </>
  );
}

export function Passkey({ kcContext, i18n }: Page<"webauthn-authenticate.ftl">) {
  const { url, authenticators } = kcContext;
  const { msgStr } = i18n;
  const [asks, setAsks] = useState(false);
  usePasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsPasskeyTitle")}
      lead={msgStr("kdsPasskeyLead")}
    >
      <ActionRow
        id={PASSKEY_BUTTON}
        type="button"
        onClick={() => setAsks(true)}
        tile={<IconTile tint="copper" icon={<FingerprintPattern />} waits={asks} />}
        title={msgStr("kdsPasskeyUse")}
        detail={asks ? msgStr("kdsPasskeyWaiting") : undefined}
      />
      <PasskeyForms
        action={url.loginAction}
        known={authenticators.authenticators.map((one) => one.credentialId)}
      />
    </Stage>
  );
}

export function PasskeyAtName({
  kcContext,
  i18n,
}: Page<"login-passkeys-conditional-authenticate.ftl">) {
  const { url, realm, login, usernameHidden, messagesPerField, authenticators } = kcContext;
  const { msgStr } = i18n;
  usePasskeyAtName({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  const wrong = messagesPerField.existsError("username");
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsSignIn")}
      wrong={wrong}
      problem={wrong ? messagesPerField.get("username") : undefined}
      quiet={wrong}
      below={
        <Way id={PASSKEY_BUTTON} icon={<FingerprintPattern />}>
          {msgStr("kdsPasskeySignIn")}
        </Way>
      }
    >
      <PasskeyForms
        action={url.loginAction}
        known={authenticators?.authenticators.map((one) => one.credentialId)}
      />
      {realm.password && (
        <form id="kc-form-login" action={url.loginAction} method="post" noValidate>
          {usernameHidden ? (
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
          ) : (
            <TextRow
              id="username"
              name="username"
              label={msgStr("kdsUsernameOrEmail")}
              defaultValue={login.username ?? ""}
              autoFocus
              autoComplete="username webauthn"
              autoCapitalize="none"
              spellCheck={false}
              required
              aria-invalid={wrong}
              end={<Go label={msgStr("kdsContinue")} name="login" id="kc-login" />}
            />
          )}
        </form>
      )}
    </Stage>
  );
}

function computerName(): string {
  const agent = navigator.userAgent;
  for (const name of ["iPhone", "iPad", "Android", "Mac", "Windows", "Linux"])
    if (agent.includes(name)) return name;
  return "";
}

export function NewPasskey({ kcContext, i18n }: Page<"webauthn-register.ftl">) {
  const { url, isSetRetry, isAppInitiatedAction } = kcContext;
  const { msgStr } = i18n;
  const [asks, setAsks] = useState(false);
  const name = useRef<HTMLInputElement>(null);
  useNewPasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  useEffect(() => {
    const box = window.prompt;
    window.prompt = (_question, first) => name.current?.value.trim() || first || "";
    return () => {
      window.prompt = box;
    };
  }, []);
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsPasskeyNewTitle")}
      lead={msgStr("kdsPasskeyNewLead")}
      quiet={kcContext.message?.type === "warning"}
      below={
        !isSetRetry &&
        isAppInitiatedAction && (
          <form action={url.loginAction} id="kc-webauthn-settings-form" method="post">
            <button
              type="submit"
              id="cancelWebAuthnAIA"
              name="cancel-aia"
              value="true"
              className={quietLink}
            >
              {msgStr("kdsNotNow")}
            </button>
          </form>
        )
      }
    >
      <form id="register" action={url.loginAction} method="post">
        <TextRow
          ref={name}
          id="passkey-name"
          label={msgStr("kdsPasskeyName")}
          defaultValue={computerName()}
          autoComplete="off"
          maxLength={64}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            document.getElementById(PASSKEY_BUTTON)?.click();
          }}
        />
        <ActionRow
          id={PASSKEY_BUTTON}
          type="button"
          onClick={() => setAsks(true)}
          tile={<IconTile tint="copper" icon={<FingerprintPattern />} waits={asks} />}
          title={msgStr("kdsPasskeyCreate")}
          detail={asks ? msgStr("kdsPasskeyWaiting") : undefined}
        />
        <SignOutOthers shown={!!isAppInitiatedAction} label={msgStr("kdsSignOutOthers")} />
        <input type="hidden" id="clientDataJSON" name="clientDataJSON" />
        <input type="hidden" id="attestationObject" name="attestationObject" />
        <input type="hidden" id="publicKeyCredentialId" name="publicKeyCredentialId" />
        <input type="hidden" id="authenticatorLabel" name="authenticatorLabel" />
        <input type="hidden" id="transports" name="transports" />
        <input type="hidden" id="authenticatorAttachment" name="authenticatorAttachment" />
        <input type="hidden" id="error" name="error" />
      </form>
    </Stage>
  );
}

export function PasskeyFailed({ kcContext, i18n }: Page<"webauthn-error.ftl">) {
  const { url, isAppInitiatedAction, execution } = kcContext;
  const { msgStr } = i18n;
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsPasskeyFailedTitle")}
      sign="failed"
      below={
        isAppInitiatedAction && (
          <form action={url.loginAction} id="kc-webauthn-settings-form" method="post">
            <button
              type="submit"
              id="cancelWebAuthnAIA"
              name="cancel-aia"
              value="true"
              className={quietLink}
            >
              {msgStr("kdsCancel")}
            </button>
          </form>
        )
      }
    >
      <form id="kc-error-credential-form" action={url.loginAction} method="post">
        <ActionRow
          id="kc-try-again"
          tile={<IconTile tint="copper" icon={<RotateCw />} />}
          title={msgStr("kdsTryAgain")}
        />
        <input type="hidden" id="executionValue" name="authenticationExecution" value={execution} />
        <input type="hidden" id="isSetRetry" name="isSetRetry" value="retry" />
      </form>
    </Stage>
  );
}
