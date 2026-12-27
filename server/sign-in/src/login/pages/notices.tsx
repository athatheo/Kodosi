import {
  ArrowRight,
  DoorClosed,
  LogOut,
  MessageSquareText,
  NotebookPen,
  RotateCcw,
  SquareTerminal,
  Trash,
  UserRoundX,
} from "lucide-react";
import { type ComponentProps, useEffect } from "react";

import { WideButton } from "../../parts/button";
import { cn } from "../../parts/cn";
import { ActionRow, rule } from "../../parts/rows";
import { CancelAction, QuietLink } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { dropCode } from "../device";
import { isMessage, plain, say, sayKey } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";

/** The last page of a sign-in, whatever came of it. The code that this tab holds ends with it. */
function End(stage: ComponentProps<typeof Stage>) {
  useEffect(dropCode, []);
  return <Stage quiet {...stage} />;
}

function Denied() {
  return <End title={say("kdsDeniedTitle")} lead={say("oauth2DeviceConsentDeniedMessage")} />;
}

function backTo(client: { name?: string } | undefined): string {
  return say("kdsBackTo", client?.name ? sayKey(client.name) : "Kodosi");
}

export function Info({
  messageHeader,
  message,
  requiredActions,
  skipLink,
  pageRedirectUri,
  actionUri,
  client,
}: Page<"info.ftl">) {
  if (isMessage(messageHeader, "oauth2DeviceVerificationCompleteHeader"))
    return (
      <End
        title={say("oauth2DeviceVerificationCompleteHeader")}
        lead={say("oauth2DeviceVerificationCompleteMessage")}
        sign="done"
        banner
        foot={false}
      />
    );
  if (isMessage(message.summary, "userDeletedSuccessfully"))
    return <End title={say("userDeletedSuccessfully")} lead={say("kdsDeletedLead")} />;
  if (isMessage(message.summary, "oauth2DeviceConsentDeniedMessage")) return <Denied />;

  const on = skipLink
    ? undefined
    : pageRedirectUri
      ? { href: pageRedirectUri, title: backTo(client) }
      : actionUri
        ? { href: actionUri, title: say("kdsContinue") }
        : client?.baseUrl
          ? { href: client.baseUrl, title: backTo(client) }
          : undefined;
  const said = plain(messageHeader ? sayKey(messageHeader) : message.summary).trim();
  const more = !messageHeader
    ? requiredActions?.map((step) => sayKey(`requiredAction.${step}`)).join(", ")
    : messageHeader !== "accountUpdatedTitle" && plain(message.summary);
  const short = said.length <= 34;
  const signedOut = location.pathname.includes("/openid-connect/logout");
  return (
    <End
      title={short ? said.replace(/\.$/, "") : say(on ? "kdsOneMoreStep" : "kdsNoteTitle")}
      lead={short ? more : [said, more].filter(Boolean).join(" ")}
      sign={
        isMessage(messageHeader, "oauth2DeviceVerificationFailedHeader")
          ? "failed"
          : message.type === "success" && !signedOut
            ? "done"
            : undefined
      }
    >
      {on && <ActionRow {...on} tile={<IconTile tint="copper" icon={<ArrowRight />} />} />}
    </End>
  );
}

export function Failure({ message, client, skipLink }: Page<"error.ftl">) {
  if (isMessage(message.summary, "oauth2DeviceConsentDeniedMessage")) return <Denied />;
  return (
    <End title={say("kdsErrorTitle")} lead={plain(message.summary)} sign="failed">
      {!skipLink && client?.baseUrl && (
        <ActionRow
          href={client.baseUrl}
          id="backToApplication"
          tile={<IconTile tint="copper" icon={<ArrowRight />} />}
          title={backTo(client)}
        />
      )}
    </End>
  );
}

export function Expired({ url }: Page<"login-page-expired.ftl">) {
  return (
    <Stage title={say("kdsExpiredTitle")}>
      <ActionRow
        href={url.loginRestartFlowUrl}
        id="loginRestartLink"
        tile={<IconTile tint="copper" icon={<RotateCcw />} />}
        title={say("kdsStartAgain")}
      />
      <ActionRow
        href={url.loginAction}
        id="loginContinueLink"
        tile={<IconTile tint="shell" icon={<ArrowRight />} />}
        title={say("kdsContinueWhere")}
      />
    </Stage>
  );
}

export function SignOut({ url, logoutConfirm, client }: Page<"logout-confirm.ftl">) {
  return (
    <Stage
      title={say("kdsSignOutTitle")}
      below={
        !logoutConfirm.skipLink &&
        client?.baseUrl && <QuietLink href={client.baseUrl}>{backTo(client)}</QuietLink>
      }
    >
      <form action={url.logoutConfirmAction} method="post">
        <ActionRow
          name="confirmLogout"
          id="kc-logout"
          value="true"
          tile={<IconTile tint="shell" icon={<LogOut />} />}
          title={say("kdsSignOut")}
        />
        <input type="hidden" name="session_code" value={logoutConfirm.code} />
      </form>
    </Stage>
  );
}

export function RemoveWay({ url, credentialLabel }: Page<"delete-credential.ftl">) {
  const form = "kc-delete-credential";
  return (
    <Stage
      tab={say("kdsRemove")}
      title={say("kdsRemoveTitle", credentialLabel)}
      below={<CancelAction form={form} />}
    >
      <form id={form} action={url.loginAction} method="post">
        <ActionRow
          name="accept"
          id="kc-accept"
          value="true"
          tile={<IconTile tint="red" icon={<Trash />} />}
          title={say("kdsRemove")}
        />
      </form>
    </Stage>
  );
}

export function DeleteAccount({ url, triggered_from_aia }: Page<"delete-account-confirm.ftl">) {
  const form = "kc-delete-account";
  const lines = [
    { icon: UserRoundX, text: say("kdsDeleteGoes") },
    { icon: NotebookPen, text: say("kdsDeleteNotes") },
    { icon: DoorClosed, text: say("kdsDeleteProjects") },
    { icon: MessageSquareText, text: say("kdsDeleteWords") },
    { icon: SquareTerminal, text: say("kdsDeleteSessions") },
  ];
  return (
    <Stage
      title={say("kdsDeleteTitle")}
      lead={say("kdsDeleteLead")}
      below={triggered_from_aia && <CancelAction form={form}>{say("kdsKeepAccount")}</CancelAction>}
    >
      <ul className="flex flex-col gap-3 px-[18px] pt-5 pb-4">
        {lines.map(({ icon: Icon, text }, i) => (
          <li
            key={text}
            className="rise flex items-start gap-3 text-[14.5px] leading-[21px] text-ink"
            style={{ animationDelay: `${80 + i * 60}ms` }}
          >
            <Icon
              className="mt-0.5 size-[17px] shrink-0 text-ink-muted"
              strokeWidth={2}
              aria-hidden
            />
            <span>{text}</span>
          </li>
        ))}
      </ul>
      <form id={form} action={url.loginAction} method="post" className={cn(rule, "p-3")}>
        {/* Without autofocus, a stray keypress cannot delete the account. */}
        <WideButton variant="danger" id="kc-delete">
          <Trash />
          {say("kdsDelete")}
        </WideButton>
      </form>
    </Stage>
  );
}
