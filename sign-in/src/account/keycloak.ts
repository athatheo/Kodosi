import Keycloak from "keycloak-js";

import type { KcContext } from "./KcContext";
import {
  type AccountService,
  type Field,
  type Held,
  type Linked,
  type Person,
  type Problem,
  type Program,
  Refused,
  type Session,
  Unreachable,
  type Way,
} from "./service";

interface RawPerson {
  username?: string;
  email?: string;
  firstName?: string;
  lastName?: string;
  attributes?: Record<string, string[]>;
  userProfileMetadata?: {
    attributes?: {
      name: string;
      displayName?: string;
      required?: boolean;
      readOnly?: boolean;
      multivalued?: boolean;
      annotations?: Record<string, unknown> | null;
    }[];
  };
  [more: string]: unknown;
}
interface RawWay {
  type: string;
  createAction?: string;
  updateAction?: string;
  removeable?: boolean;
  userCredentialMetadatas?: {
    credential: { id: string; userLabel?: string; createdDate?: number; credentialData?: string };
  }[];
}
interface RawDevice {
  os?: string;
  mobile?: boolean;
  sessions?: {
    id: string;
    lastAccess?: number;
    browser?: string;
    current?: boolean;
    clients?: { clientId: string; clientName?: string }[];
  }[];
}
interface RawLinked {
  providerAlias: string;
  displayName?: string;
  providerName?: string;
  connected?: boolean;
  linkedUsername?: string;
}
interface RawProgram {
  clientId: string;
  clientName?: string;
  offlineAccess?: boolean;
  consent?: unknown;
}
interface RawRefusal {
  field?: string;
  errorMessage?: string;
  params?: unknown[];
  errors?: RawRefusal[];
}

const OWN = new Set(["username", "email", "firstName", "lastName"]);

function textOf(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function known(name: string | undefined): string {
  return !name || /^(other|unknown)$/i.test(name) ? "" : name;
}

function refusal(data: RawRefusal | undefined): Refused | null {
  const said = (data?.errors?.length ? data.errors : data ? [data] : []).filter(
    (one) => one.errorMessage,
  );
  if (!said.length) return null;
  const problems: Problem[] = said.map((one) => ({
    key: one.errorMessage as string,
    params: (one.params ?? []).map(String),
  }));
  return new Refused(
    problems,
    said.flatMap((one) => (one.field ? [one.field] : [])),
  );
}

// Polyfill Promise.withResolvers for Safari < 17.4, required by keycloak-js.
if (!Promise.withResolvers)
  Promise.withResolvers = <T>() => {
    let resolve!: PromiseWithResolvers<T>["resolve"];
    let reject!: PromiseWithResolvers<T>["reject"];
    const promise = new Promise<T>((keep, refuse) => {
      resolve = keep;
      reject = refuse;
    });
    return { promise, resolve, reject };
  };

let opened: Promise<AccountService> | undefined;

export function openAccount(kcContext: KcContext): Promise<AccountService> {
  opened ??= open(kcContext).catch((error: unknown) => {
    opened = undefined;
    throw error;
  });
  return opened;
}

async function clockSkew(realmUrl: string): Promise<number | null> {
  try {
    const asked = Date.now();
    const answer = await fetch(`${realmUrl}/kodosi-time`, { cache: "no-store" });
    const { now } = (await answer.json()) as { now?: unknown };
    if (!answer.ok || typeof now !== "number" || !Number.isFinite(now)) return null;
    return Math.round(((asked + Date.now()) / 2 - now) / 1000);
  } catch {
    return null;
  }
}

async function open(kcContext: KcContext): Promise<AccountService> {
  const realmUrl = `${kcContext.authServerUrl.replace(/\/+$/, "")}/realms/${encodeURIComponent(kcContext.realm.name)}`;
  const keycloak = new Keycloak({
    url: kcContext.authServerUrl,
    realm: kcContext.realm.name,
    clientId: kcContext.clientId,
  });
  let came: AccountService["came"] = null;
  keycloak.onActionUpdate = (status, action) => {
    came = { status, action: action ?? "" };
  };
  // Measure server clock skew before init so DPoP proofs pass on devices with skewed clocks
  // (keycloak-js otherwise timestamps the first proof using the local clock alone).
  const skew = await clockSkew(realmUrl);
  try {
    await keycloak.init({
      onLoad: "login-required",
      checkLoginIframe: false,
      logoutMethod: "POST",
      locale: kcContext.locale,
      ...(skew === null ? {} : { timeSkew: skew, dpopConfig: { mode: "auto" } }),
    });
  } catch {
    throw new Unreachable();
  }

  const base = `${realmUrl}/account`;
  const away = <T>() => new Promise<T>(() => {});

  async function call<T>(path: string, method = "GET", body?: unknown): Promise<T> {
    try {
      await keycloak.updateToken(5);
    } catch {
      if (keycloak.token) throw new Unreachable();
      void keycloak.login();
      return away();
    }
    let response: Response;
    try {
      response = await keycloak.fetch(base + path, {
        method,
        headers: {
          Accept: "application/json",
          Authorization: `Bearer ${keycloak.token}`,
          ...(body === undefined ? {} : { "Content-Type": "application/json" }),
        },
        ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      });
    } catch {
      throw new Unreachable();
    }
    if (response.status === 401) {
      void keycloak.login();
      return away();
    }
    const text = await response.text();
    let data: unknown;
    try {
      data = text ? JSON.parse(text) : undefined;
    } catch {
      if (response.ok) throw new Unreachable();
    }
    if (!response.ok)
      throw (
        refusal(data as RawRefusal) ??
        new Unreachable(response.status === 403 || response.status === 404)
      );
    return data as T;
  }

  const optional = <T>(list: Promise<T[]>): Promise<T[]> =>
    list.catch((error: unknown) => {
      if (error instanceof Unreachable && error.denied) return [];
      throw error;
    });

  // Serialize read-modify-write saves because Keycloak's account POST replaces the full record.
  let saved: Promise<unknown> = Promise.resolve();
  const save: AccountService["save"] = (values) => {
    const next = saved
      .catch(() => {})
      .then(async () => {
        const { userProfileMetadata: _, ...record } = await call<RawPerson>(
          "/?userProfileMetadata=false",
        );
        const attributes = { ...record.attributes };
        for (const [name, value] of Object.entries(values)) {
          if (OWN.has(name)) record[name] = value;
          else attributes[name] = [value];
        }
        await call("/", "POST", { ...record, attributes });
      });
    saved = next;
    return next;
  };

  return {
    came,

    async person(): Promise<Person> {
      const record = await call<RawPerson>("/?userProfileMetadata=true");
      const fields: Field[] = (record.userProfileMetadata?.attributes ?? []).map((one) => ({
        name: one.name,
        label: one.displayName || one.name,
        value: OWN.has(one.name)
          ? textOf(record[one.name])
          : (record.attributes?.[one.name]?.[0] ?? ""),
        required: !!one.required,
        readOnly: !!one.readOnly || !!one.multivalued,
      }));
      const emailStep = !!record.userProfileMetadata?.attributes?.find(
        (one) => one.name === "email",
      )?.annotations?.["kc.required.action.supported"];
      return { username: record.username ?? "", email: record.email ?? "", emailStep, fields };
    },

    save,

    async ways(): Promise<Way[]> {
      const raw = await call<RawWay[]>("/credentials");
      return raw.map((way) => ({
        type: way.type,
        ...(way.createAction ? { create: way.createAction } : {}),
        ...(way.updateAction ? { update: way.updateAction } : {}),
        removable: !!way.removeable,
        held: (way.userCredentialMetadatas ?? []).map(({ credential }): Held => {
          let codes: { remainingCodes?: unknown; totalCodes?: unknown } = {};
          try {
            codes = JSON.parse(credential.credentialData ?? "{}") ?? {};
          } catch {}
          // Keycloak returns -1 for credentials from an external user store.
          const created = credential.createdDate ?? 0;
          return {
            id: credential.id,
            ...(credential.userLabel ? { label: credential.userLabel } : {}),
            ...(created > 0 ? { created } : {}),
            ...(typeof codes.remainingCodes === "number" ? { left: codes.remainingCodes } : {}),
            ...(typeof codes.totalCodes === "number" ? { total: codes.totalCodes } : {}),
          };
        }),
      }));
    },

    async sessions(): Promise<Session[]> {
      const raw = await call<RawDevice[]>("/sessions/devices");
      // Deduplicate by session ID: Keycloak can return both an online and an offline entry for the
      // same session.
      const sessions = new Map<string, Session>();
      for (const device of raw) {
        for (const session of device.sessions ?? []) {
          const twin = sessions.get(session.id);
          const programs = (session.clients ?? [])
            .filter((one) => one.clientId !== kcContext.clientId)
            .map((one) => one.clientName || one.clientId);
          sessions.set(session.id, {
            id: session.id,
            browser: known(session.browser?.split("/")[0]),
            os: known(device.os),
            mobile: !!device.mobile,
            current: !!session.current || !!twin?.current,
            lastAccess: Math.max((session.lastAccess ?? 0) * 1000, twin?.lastAccess ?? 0),
            programs: [...new Set([...(twin?.programs ?? []), ...programs])],
          });
        }
      }
      return [...sessions.values()].toSorted(
        (a, b) => Number(b.current) - Number(a.current) || b.lastAccess - a.lastAccess,
      );
    },
    endSession: (id) => call(`/sessions/${encodeURIComponent(id)}`, "DELETE"),
    endOtherSessions: () => call("/sessions?current=false", "DELETE"),

    async linked(): Promise<Linked[]> {
      if (!kcContext.isLinkedAccountsEnabled) return [];
      const raw = await optional(call<RawLinked[]>("/linked-accounts"));
      return raw.map((one) => ({
        alias: one.providerAlias,
        name: one.displayName || one.providerName || one.providerAlias,
        ...(one.providerName ? { providerId: one.providerName } : {}),
        connected: !!one.connected,
        ...(one.linkedUsername ? { as: one.linkedUsername } : {}),
      }));
    },
    unlink: (alias) => call(`/linked-accounts/${encodeURIComponent(alias)}`, "DELETE"),

    async programs(): Promise<Program[]> {
      if (kcContext.isViewApplicationsEnabled === false) return [];
      const raw = await optional(call<RawProgram[]>("/applications"));
      return raw
        .filter((one) => one.consent || one.offlineAccess)
        .map((one) => ({
          clientId: one.clientId,
          name: one.clientName || one.clientId,
          stays: !!one.offlineAccess,
        }));
    },
    revoke: (clientId) => call(`/applications/${encodeURIComponent(clientId)}/consent`, "DELETE"),

    async setLanguage(tag) {
      await save({ locale: tag });
      location.reload();
      return away();
    },

    act(action) {
      void keycloak.login({ action });
    },
    signOut() {
      void keycloak.logout({ redirectUri: location.origin + kcContext.baseUrl.path });
    },
  };
}
