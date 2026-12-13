import { Check, Mail, SquareArrowUpRightExit } from "lucide-react";
import { useEffect, useState } from "react";

import { CodeCells } from "../../parts/code";
import { ActionRow, Go, TextRow } from "../../parts/rows";
import { QuietLink, quietLink } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { Stage } from "../stage";
import type { Page } from "./props";

const INBOXES = [
  { name: "Gmail", href: "https://mail.google.com/", ends: ["gmail.com", "googlemail.com"] },
  {
    name: "Outlook",
    href: "https://outlook.live.com/mail/",
    ends: ["outlook.com", "hotmail.com", "live.com", "msn.com"],
  },
  { name: "iCloud Mail", href: "https://www.icloud.com/mail", ends: ["icloud.com", "me.com"] },
  {
    name: "Proton Mail",
    href: "https://mail.proton.me/",
    ends: ["proton.me", "protonmail.com", "pm.me"],
  },
  { name: "Yahoo Mail", href: "https://mail.yahoo.com/", ends: ["yahoo.com", "ymail.com"] },
  { name: "Fastmail", href: "https://app.fastmail.com/", ends: ["fastmail.com", "fastmail.fm"] },
];

function inboxOf(address: string | undefined) {
  const domain = address?.split("@")[1]?.trim().toLowerCase();
  return domain ? INBOXES.find((one) => one.ends.includes(domain)) : undefined;
}

const SENT_SHOWN_MS = 2600;

function useResend(seconds: number, resent: boolean) {
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    if (seconds <= 0 && !resent) return;
    const start = Date.now();
    const steadyStart = performance.now();
    const duration = Math.max(seconds * 1000, resent ? SENT_SHOWN_MS : 0);
    let timer: number;
    // The tab may sleep in the inbox. A clock correction must not extend the wait.
    const refresh = () => {
      window.clearTimeout(timer);
      const passed = Math.max(performance.now() - steadyStart, Date.now() - start);
      setElapsed(passed);
      if (passed >= duration || document.hidden) return;
      const tick = 1000 - (passed % 1000);
      const next = resent && passed < SENT_SHOWN_MS ? Math.min(tick, SENT_SHOWN_MS - passed) : tick;
      timer = window.setTimeout(refresh, Math.ceil(next));
    };
    refresh();
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener("pageshow", refresh);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener("pageshow", refresh);
    };
  }, [seconds, resent]);
  return {
    wait: Math.max(0, seconds - Math.floor(elapsed / 1000)),
    sent: resent && elapsed < SENT_SHOWN_MS,
  };
}

export function Email({ kcContext, i18n }: Page<"kodosi-email.ftl">) {
  const { url, messagesPerField, kodosiFlow, kodosiEmail, kodosiBack } = kcContext;
  const { msgStr } = i18n;
  const wrong = messagesPerField.existsError("email");
  const form = "kodosi-email-form";
  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsEmailTitle")}
      lead={msgStr("kdsEmailLead")}
      wrong={wrong}
      problem={wrong ? messagesPerField.get("email") : undefined}
      quiet={wrong}
      below={
        <>
          {kodosiBack && (
            <button type="submit" form={form} name="back" value="true" className={quietLink}>
              {msgStr("kdsBack")}
            </button>
          )}
          {kodosiFlow === "sign-up" && (
            <QuietLink href={url.loginUrl}>{msgStr("kdsHaveAccount")}</QuietLink>
          )}
        </>
      }
    >
      <form id={form} action={url.loginAction} method="post" noValidate>
        <TextRow
          id="email"
          name="email"
          type="email"
          label={msgStr("kdsEmail")}
          defaultValue={kodosiEmail ?? ""}
          autoFocus
          autoComplete="email"
          required
          aria-invalid={wrong}
          end={<Go label={msgStr("kdsSendCode")} />}
        />
      </form>
    </Stage>
  );
}

export function MailCode({ kcContext, i18n }: Page<"kodosi-code.ftl">) {
  const { url, messagesPerField, auth, kodosiFlow, kodosiEmail, kodosiDigits } = kcContext;
  const { msgStr } = i18n;
  const reset = kodosiFlow === "reset";
  const named = auth?.attemptedUsername ?? "";
  const wrong = messagesPerField.existsError("code");
  const form = "kodosi-code-form";
  const inbox = inboxOf(reset ? named : kodosiEmail);
  const { wait, sent } = useResend(kcContext.kodosiWait, kcContext.kodosiResent);

  const later = <span className="tabular-nums">{msgStr("kdsSendAgainIn", `${wait}`)}</span>;
  const resend = sent ? (
    <ActionRow
      type="button"
      disabled
      tile={<IconTile tint="green" icon={<Check />} />}
      title={<span className="pop inline-block">{msgStr("kdsSentAgain")}</span>}
      detail={wait > 0 && later}
    />
  ) : wait > 0 ? (
    <ActionRow
      type="button"
      disabled
      tile={<IconTile tint="teal" icon={<Mail />} />}
      title={msgStr("kdsSendNewCode")}
      detail={later}
    />
  ) : (
    <ActionRow
      name="resend"
      value="true"
      tile={<IconTile tint="teal" icon={<Mail />} />}
      title={msgStr("kdsSendNewCode")}
    />
  );

  return (
    <Stage
      kcContext={kcContext}
      i18n={i18n}
      title={msgStr("kdsMailCodeTitle")}
      lead={
        reset ? msgStr("kdsMailCodeLeadReset", named) : msgStr("kdsMailCodeLead", kodosiEmail ?? "")
      }
      wrong={wrong}
      problem={wrong ? messagesPerField.get("code") : undefined}
      quiet={wrong}
      below={
        reset ? (
          <QuietLink href={url.loginUrl}>{msgStr("kdsBackToSignIn")}</QuietLink>
        ) : (
          <button type="submit" form={form} name="other" value="true" className={quietLink}>
            {msgStr("kdsOtherEmail")}
          </button>
        )
      }
    >
      <form id={form} action={url.loginAction} method="post" noValidate>
        <CodeCells
          id="code"
          name="code"
          length={kodosiDigits}
          half
          label={msgStr("kdsMailCode")}
          invalid={wrong}
          autoFocus
        />
        {inbox && (
          <ActionRow
            href={inbox.href}
            target="_blank"
            rel="noreferrer"
            tile={<IconTile tint="teal" icon={<Mail />} waits />}
            title={msgStr("kdsOpenMail", inbox.name)}
            end={<SquareArrowUpRightExit className="size-4 shrink-0 text-ink-faint" />}
          />
        )}
        {resend}
      </form>
    </Stage>
  );
}
