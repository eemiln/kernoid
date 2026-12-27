// SPDX-License-Identifier: AGPL-3.0-or-later
// End-to-end encryption in the web app (KPR 0006): kernoid's own OpenPGP code as WebAssembly (`@kernoid/e2e`), loaded
// only when needed; the account's key made here and kept on the server only as protected copies; unlocked with a
// passkey (its PRF extension gives the passphrase) or the recovery code; the keys of others looked up over JMAP.
// The unlocked key lives in the WebAssembly memory of this page and is gone when it closes.

import { base64urlEncode, requestOptions } from "@kernoid/sdk";

import { JmapError, problemOf } from "../errors.js";
import { type Jmap, MAIL } from "../jmap.js";

export const OPENPGP = "https://kernoid.dev/jmap/openpgp";

type Wasm = typeof import("@kernoid/e2e");
export type Keyring = InstanceType<Wasm["Keyring"]>;

export type Rule = "allowed" | "required" | "forbidden";

export interface Settings {
  mail: boolean;
  policy: { mail: Rule; vaults: Rule; collections: Rule; recovery: boolean };
  recoveryKey: { id: string; publicKey: string } | null;
}

export interface KeyCopy {
  protected: string;
  salt: string | null;
}

export interface Key {
  id: string;
  kind: "pqc" | "compatible";
  publicKey: string;
  created: string;
  retired: string | null;
  copies: Record<string, KeyCopy>;
}

let wasm: Promise<Wasm> | undefined;

/** The WebAssembly module, loaded at its first use. */
export function library(): Promise<Wasm> {
  wasm ??= import("@kernoid/e2e").then(async (module) => {
    await module.default();
    return module;
  });
  return wasm;
}

const bytes = (base64: string): Uint8Array => Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
export const base64 = (data: Uint8Array): string => {
  let text = "";
  for (let i = 0; i < data.length; i += 0x8000) text += String.fromCharCode(...data.subarray(i, i + 0x8000));
  return btoa(text);
};

/** What this page knows: the settings, the account's keys, and whether its key is unlocked here. */
export const e2e = $state({
  available: false,
  settings: undefined as Settings | undefined,
  keys: [] as Key[],
  /** The fingerprint of the account's key in use, once unlocked. */
  unlocked: undefined as string | undefined,
  /** The fingerprints of earlier keys opened here: what was encrypted to them can be read. */
  opened: [] as string[],
  /** Of these the ones the newest recovery code does not open yet, though it should: see `catchUp`. */
  behind: [] as string[],
});

/** The server's state of the keys as last read: a change is made only to what the person has seen. */
let state: string | undefined;

let ring: Keyring | undefined;
/** Public keys looked up, by address: fingerprints in the keyring, or none. */
const known = new Map<string, string[]>();

async function keyring(): Promise<Keyring> {
  const module = await library();
  ring ??= new module.Keyring();
  return ring;
}

/** The key in use. */
export function current(): Key | undefined {
  return e2e.keys.find((key) => !key.retired);
}

/** The labels of a key's copies for passkeys. */
export const passkeysOf = (key: Key | undefined): string[] => Object.keys(key?.copies ?? {}).filter((label) => label.startsWith("passkey:"));

/** Earlier keys not opened here that a recovery code or a passkey may open. */
export function closed(): Key[] {
  return e2e.keys.filter((key) => key.retired && !e2e.opened.includes(key.id) && (key.copies.recovery || passkeysOf(key).length > 0));
}

function own(jmap: Jmap): string {
  return jmap.account(OPENPGP);
}

/** Reads the settings and keys – nothing is loaded if the server has no end-to-end extension. */
export async function refresh(jmap: Jmap): Promise<void> {
  e2e.available = OPENPGP in (jmap.session.capabilities ?? {});
  if (!e2e.available) return;
  const responses = await jmap.request(
    [OPENPGP],
    [
      ["E2eSettings/get", { accountId: own(jmap) }, "s"],
      ["OpenPgpKey/get", { accountId: own(jmap) }, "k"],
    ],
  );
  e2e.settings = (responses.get("s")?.[0]?.list as Settings[] | undefined)?.[0];
  const keys = responses.get("k")?.[0];
  state = keys?.state as string | undefined;
  e2e.keys = (keys?.list as Key[] | undefined) ?? [];
  // Replaced elsewhere: what was open here is an earlier one now.
  const replaced = e2e.keys.find((key) => key.id === e2e.unlocked && key.retired);
  if (replaced) {
    e2e.unlocked = undefined;
    note(replaced);
  }
}

/** A passkey's label (KPR 0006, 4.2): the SHA-256 of its credential id, as credential ids may be long. */
async function passkeyLabel(rawId: ArrayBuffer): Promise<string> {
  return `passkey:${base64urlEncode(await crypto.subtle.digest("SHA-256", rawId))}`;
}

/** The step-up challenge of the session, which names the account's passkeys. */
async function challenge(): Promise<PublicKeyCredentialRequestOptions> {
  const response = await fetch("/v1/sessions/current/passkey/start", {
    method: "POST",
    headers: { "kernoid-csrf": "1", accept: "application/json" },
    credentials: "same-origin",
  });
  if (!response.ok) throw problemOf(response.status, await response.text());
  const { options } = (await response.json()) as { options: unknown };
  return requestOptions(options).publicKey!;
}

const credentialId = ({ id }: PublicKeyCredentialDescriptor): ArrayBuffer => (id instanceof ArrayBuffer ? id : (id as Uint8Array).slice().buffer);

/** The labels of the account's passkeys, whether or not a key has copies for them; it must have one. */
export async function passkeyLabels(): Promise<string[]> {
  return Promise.all(((await challenge()).allowCredentials ?? []).map((credential) => passkeyLabel(credentialId(credential))));
}

/** Asks for a passkey of the account with its PRF extension – the step-up challenge of the session names the
 * account's passkeys and the relying party. `salts` by label, or one `fresh` salt for a passkey yet to be added. */
async function passkeyPrf(salts: Record<string, Uint8Array> | Uint8Array): Promise<{ label: string; secret: string; salt: Uint8Array }> {
  const publicKey = await challenge();
  let prf: Record<string, unknown>;
  const byLabel = new Map<string, Uint8Array>();
  if (salts instanceof Uint8Array) {
    prf = { eval: { first: salts } };
  } else {
    const byCredential: Record<string, { first: Uint8Array }> = {};
    for (const credential of publicKey.allowCredentials ?? []) {
      const id = credentialId(credential);
      const label = await passkeyLabel(id);
      const salt = salts[label];
      if (salt) {
        byCredential[base64urlEncode(id)] = { first: salt };
        byLabel.set(label, salt);
      }
    }
    if (Object.keys(byCredential).length === 0) throw new Error("None of your passkeys unlocks this key.");
    prf = { evalByCredential: byCredential };
  }
  const credential = (await navigator.credentials.get({ publicKey: { ...publicKey, extensions: { prf } as AuthenticationExtensionsClientInputs } })) as PublicKeyCredential | null;
  const first = (credential?.getClientExtensionResults() as { prf?: { results?: { first?: ArrayBuffer } } }).prf?.results?.first;
  if (!credential || !first) throw new Error("This passkey cannot unlock keys.");
  const label = await passkeyLabel(credential.rawId);
  return { label, secret: base64(new Uint8Array(first)), salt: salts instanceof Uint8Array ? salts : (byLabel.get(label) ?? new Uint8Array()) };
}

/** Changes keys, if they are still as this page last read them. */
async function change(jmap: Jmap, what: { create?: Record<string, unknown>; update?: Record<string, unknown> }, seen = state): Promise<void> {
  await jmap.set([OPENPGP], "OpenPgpKey", own(jmap), what, seen === undefined ? {} : { ifInState: seen });
}

/** A key made here that the server does not know yet, and the recovery code that will open it. */
export interface NewKey {
  id: string;
  code: string;
  addresses: string[];
  object: { publicKey: string; copies: Record<string, KeyCopy> };
  /** The keys as they were when it was made. */
  seen: string | undefined;
}

/** Makes a key on this page and its recovery code. Nothing changes at the server: that is for `useKey`, once the person has kept the
 * code – until then every earlier way to a key stays as it is. */
export async function makeKey(kind: "pqc" | "compatible", addresses: string[]): Promise<NewKey> {
  const module = await library();
  const keys = await keyring();
  const id = keys.generate(kind, addresses);
  const code = module.recoveryCode();
  const copies: Record<string, KeyCopy> = { recovery: await copyFor(id, code) };
  const tenant = await tenantCopy(id);
  if (tenant) copies.tenant = tenant;
  return { id, code, addresses, object: { publicKey: base64(keys.publicKey(id)), copies }, seen: state };
}

/** Forgets a key that was made and is not used. */
export async function dropKey(made: NewKey): Promise<void> {
  (await keyring()).forget(made.id);
}

/** A copy of a key unlocked here that a recovery code opens. */
async function copyFor(id: string, code: string): Promise<KeyCopy> {
  const module = await library();
  return { protected: base64((await keyring()).protect(id, module.normalizeRecoveryCode(code))), salt: null };
}

/** Said when it is not known what became of a change. */
export const UNKNOWN =
  "It is not known whether the change was made: the connection broke off, or the server did not finish. Keep the new recovery code and the old one, and load the page again.";

/** Errors with which the server says that it did not do what it was asked. Any other – an answer that never came, a login that
 * ended, a failure on the way – says nothing about that. */
const REFUSED = new Set([
  "stateMismatch", "loginRequired", "mfaRequired", "forbidden", "invalidProperties", "invalidPatch", "invalidArguments", "alreadyExists", "notFound", "overQuota", "tooLarge",
]);

/** Does `work`. An error is not taken for "nothing was done": a browser sends a request again whose connection broke off, and
 * the answer is then that to the second, which the first has made impossible. So the keys are read again, and `done` says what they
 * show. Where it is not done, only a refusal is final; a request that got no answer may still arrive, and ends with
 * `lost` – or as it did, where nobody has to keep or to throw away anything because of it. */
async function certain(jmap: Jmap, work: () => Promise<unknown>, done: () => boolean, lost: string | null = UNKNOWN): Promise<void> {
  try {
    await work();
  } catch (failure) {
    const unsure = lost === null ? failure : new Error(lost);
    try {
      await refresh(jmap);
    } catch {
      throw unsure;
    }
    if (done()) return;
    throw failure instanceof JmapError && REFUSED.has(failure.type) ? failure : unsure;
  }
}

/** The key as last read has this copy. */
const has = (id: string, label: string, copy: KeyCopy): boolean => e2e.keys.find((key) => key.id === id)?.copies[label]?.protected === copy.protected;

/** Puts a key made here to use. The one in use until then is retired by the server, which asks for a recent login for it; what was
 * encrypted to it stays so. The earlier keys opened here get a copy for the new code, which then opens them all;
 * where that fails they keep their own, and `e2e.behind` has them. */
export async function useKey(jmap: Jmap, made: NewKey): Promise<void> {
  try {
    await certain(
      jmap,
      () => change(jmap, { create: { key: made.object } }, made.seen),
      () => e2e.keys.some((key) => key.id === made.id),
    );
  } catch (failure) {
    if (!(failure instanceof Error && failure.message === UNKNOWN)) await dropKey(made);
    throw failure;
  }
  e2e.opened = [...(e2e.unlocked ? [e2e.unlocked] : []), ...e2e.opened];
  e2e.unlocked = made.id;
  for (const address of made.addresses) known.delete(address.toLowerCase());
  await earlierToo(jmap, made.code);
}

/** Lets a code that opens the key in use open the earlier ones opened here, too. It is in place, whatever fails here: `e2e.behind` has
 * those that still need their old one. */
async function earlierToo(jmap: Jmap, code: string): Promise<void> {
  newest = code;
  e2e.behind = [...e2e.opened];
  await catchUp(jmap).catch(() => undefined);
}

/** Whether an old recovery code still opens a key: one that is not open here, or that the new code does not open yet. */
export const oldCodeNeeded = (): boolean => e2e.behind.length > 0 || closed().some((key) => key.copies.recovery);

/** The recovery code made last on this page, for as long as earlier keys wait for it. */
let newest: string | undefined;

/** Lets the newest recovery code open the earlier keys that were open when it was made. */
export async function catchUp(jmap: Jmap): Promise<void> {
  await refresh(jmap);
  if (!newest || e2e.behind.length === 0) return;
  const copies = new Map<string, KeyCopy>();
  for (const id of e2e.behind) copies.set(id, await copyFor(id, newest));
  const missing = (): string[] => [...copies].filter(([id, copy]) => !has(id, "recovery", copy)).map(([id]) => id);
  const update = Object.fromEntries([...copies].map(([id, copy]) => [id, { "copies/recovery": copy }]));
  try {
    await certain(jmap, () => change(jmap, { update }), () => missing().length === 0, null);
  } catch (failure) {
    // Some may have been changed, and not others.
    e2e.behind = missing();
    throw failure;
  }
  e2e.behind = [];
  newest = undefined;
  await refresh(jmap);
}

/** The copy for the tenant's recovery key (KPR 0006, 8.2): the secret key, armored, encrypted to that key. */
async function tenantCopy(fingerprint: string): Promise<KeyCopy | undefined> {
  const recovery = e2e.settings?.recoveryKey;
  if (!e2e.settings?.policy.recovery || !recovery) return undefined;
  const keys = await keyring();
  const tenant = keys.addPublic(bytes(recovery.publicKey));
  const secret = new TextEncoder().encode(keys.exportSecret(fingerprint));
  return { protected: base64(keys.encrypt(secret, [tenant], undefined, false)), salt: null };
}

/** Once unlocked: if the tenant recovers keys and the key in use has no copy for it yet – made before the tenant
 * switched recovery on, or before a new recovery key –, the copy is added. */
async function completeCopies(jmap: Jmap): Promise<void> {
  const key = current();
  if (!key || e2e.unlocked !== key.id || key.copies.tenant) return;
  const copy = await tenantCopy(key.id);
  if (!copy) return;
  await certain(jmap, () => change(jmap, { update: { [key.id]: { "copies/tenant": copy } } }), () => has(key.id, "tenant", copy), null);
  await refresh(jmap);
}

/** Unlocks with a recovery code the key in use and every earlier one the code is for. */
export async function unlockWithCode(code: string, jmap?: Jmap): Promise<void> {
  const module = await library();
  const keys = await keyring();
  const passphrase = module.normalizeRecoveryCode(code);
  let opened = false;
  let failure: unknown = new Error("no key to unlock");
  // The key in use comes last: what is said of a wrong code is about it.
  for (const key of retiredFirst()) {
    const copy = key.copies.recovery;
    if (!copy) continue;
    try {
      keys.unlock(bytes(copy.protected), passphrase);
      note(key);
      opened = true;
    } catch (error) {
      failure = error;
    }
  }
  if (!opened) throw failure;
  if (current() && !e2e.unlocked) throw new Error(OTHER_KEY);
  if (jmap) await completeCopies(jmap).catch(() => undefined);
}

/** Said to whom a code of theirs does not open the key in use, but one before it: maybe it was replaced by another. */
export const OTHER_KEY =
  "This opens an earlier key of yours, not the one in use. If you did not replace it yourself, somebody else did: change your password, then replace the key on the account page.";

const retiredFirst = (): Key[] => [...e2e.keys.filter((key) => key.retired), ...e2e.keys.filter((key) => !key.retired)];

/** Notes that a key is opened here. */
function note(key: Key): void {
  if (!key.retired) e2e.unlocked = key.id;
  else if (!e2e.opened.includes(key.id)) e2e.opened.push(key.id);
}

/** Takes the key recovered by the organisation (or kept elsewhere): it must be the key in use. It is unlocked here;
 * returned is a new recovery code – the old one may be lost –, which `useCode` puts in place once the person has kept it. */
export async function importRecovered(armored: Uint8Array): Promise<string> {
  const key = current();
  if (!key) throw new Error("no key to recover");
  const keys = await keyring();
  const fingerprint = keys.importSecret(armored);
  if (fingerprint !== key.id) {
    keys.forget(fingerprint);
    throw new Error("This is not the key in use.");
  }
  e2e.unlocked = fingerprint;
  return (await library()).recoveryCode();
}

/** Makes a recovery code the one of the key in use, which must be unlocked here, and of the earlier ones opened here. */
export async function useCode(jmap: Jmap, code: string): Promise<void> {
  const key = current();
  if (!key || e2e.unlocked !== key.id) throw new Error("unlock the key first");
  const copy = await copyFor(key.id, code);
  await certain(
    jmap,
    () => change(jmap, { update: { [key.id]: { "copies/recovery": copy } } }),
    () => has(key.id, "recovery", copy),
  );
  await earlierToo(jmap, code);
  await completeCopies(jmap).catch(() => undefined);
}

/** Whether a passkey may unlock here what is not unlocked yet. */
export const passkeyHelps = (): boolean => [...(e2e.unlocked ? [] : [current()]), ...closed()].some((key) => passkeysOf(key).length > 0);

/** Unlocks with a passkey: the key in use, or once that is open an earlier one, and every other with a copy for the same salt. A passkey gives
 * one secret for one salt each time it is asked, so keys it was added to at different times take one time each. */
export async function unlockWithPasskey(jmap?: Jmap): Promise<void> {
  const wanted = [...(e2e.unlocked ? [] : [current()]), ...closed()].filter((key) => key !== undefined);
  const salts: Record<string, Uint8Array> = {};
  for (const key of wanted) {
    for (const label of passkeysOf(key)) {
      const salt = key.copies[label]?.salt;
      if (salt) salts[label] ??= bytes(salt);
    }
  }
  const { label, secret, salt } = await passkeyPrf(salts);
  const keys = await keyring();
  for (const key of wanted) {
    const copy = key.copies[label];
    if (!copy || copy.salt !== base64(salt)) continue;
    keys.unlock(bytes(copy.protected), secret);
    note(key);
  }
  if (current() && !e2e.unlocked) throw new Error(OTHER_KEY);
  if (jmap) await completeCopies(jmap).catch(() => undefined);
}

/** Lets a passkey unlock the key in use from now on (it must be unlocked here), and the earlier ones opened here. */
export async function addPasskey(jmap: Jmap): Promise<void> {
  const key = current();
  if (!key || e2e.unlocked !== key.id) throw new Error("unlock the key first");
  const salt = crypto.getRandomValues(new Uint8Array(32));
  const { label, secret } = await passkeyPrf(salt);
  const keys = await keyring();
  const copy = (id: string): KeyCopy => ({ protected: base64(keys.protect(id, secret)), salt: base64(salt) });
  const copies = [key.id, ...e2e.opened].map((id): [string, KeyCopy] => [id, copy(id)]);
  const update = Object.fromEntries(copies.map(([id, made]) => [id, { [`copies/${label}`]: made }]));
  await certain(jmap, () => change(jmap, { update }), () => copies.every(([id, made]) => has(id, label, made)), null);
  await refresh(jmap);
}

/** What is left to open the keys a passkey has copies of, once it has none: those that nothing opens any more, and those only their
 * recovery code does. The organisation's copy is no way for the person, and of an earlier key for nobody; nor is that for a passkey that is
 * not among the account's, if these are given. */
export function without(label: string, passkeys?: string[]): { lost: Key[]; byCode: Key[] } {
  const usable = (one: string): boolean => !passkeys || !one.startsWith("passkey:") || passkeys.includes(one);
  const left = (key: Key): string[] => Object.keys(key.copies).filter((one) => one !== label && one !== "tenant" && usable(one));
  const affected = e2e.keys.filter((key) => key.copies[label]);
  return {
    lost: affected.filter((key) => left(key).length === 0),
    byCode: affected.filter((key) => left(key).join() === "recovery"),
  };
}

/** Takes a passkey's copies from every key, earlier ones, too. */
export async function removePasskey(jmap: Jmap, label: string): Promise<void> {
  const update = Object.fromEntries(e2e.keys.filter((key) => key.copies[label]).map((key) => [key.id, { [`copies/${label}`]: null }]));
  await certain(jmap, () => change(jmap, { update }), () => e2e.keys.every((key) => !key.copies[label]), null);
  await refresh(jmap);
}

/** Switches encryption of the account's mail on arrival on or off: on only with the key open here, so that nobody has mail encrypted to
 * a key they cannot open. */
export async function setMail(jmap: Jmap, on: boolean): Promise<void> {
  if (on && (!e2e.unlocked || e2e.unlocked !== current()?.id)) throw new JmapError("locked");
  await certain(jmap, () => jmap.set([OPENPGP], "E2eSettings", own(jmap), { update: { singleton: { mail: on } } }), () => e2e.settings?.mail === on, null);
  await refresh(jmap);
}

/** The key, armored and unprotected – for the user to keep elsewhere. */
export async function exportSecret(): Promise<string> {
  if (!e2e.unlocked) throw new Error("unlock the key first");
  return (await keyring()).exportSecret(e2e.unlocked);
}

/** Forgets the unlocked keys on this page. */
export async function lock(): Promise<void> {
  if (!ring) return;
  for (const key of e2e.keys) ring.forget(key.id);
  e2e.unlocked = undefined;
  e2e.opened = [];
  e2e.behind = [];
  newest = undefined;
}

/** The fingerprints of the keys of `addresses` (looked up once per page): an address without any has none. */
export async function lookup(jmap: Jmap, addresses: string[]): Promise<Map<string, string[]>> {
  const wanted = [...new Set(addresses.map((a) => a.toLowerCase()))].filter((a) => !known.has(a));
  if (wanted.length > 0) {
    const result = await jmap.call<{ list: { email: string; keys: { publicKey: string }[] }[] }>([OPENPGP], "OpenPgpKey/lookup", {
      accountId: own(jmap),
      emails: wanted,
    });
    const keys = await keyring();
    for (const entry of result.list) {
      const fingerprints: string[] = [];
      for (const key of entry.keys) {
        try {
          fingerprints.push(keys.addPublic(bytes(key.publicKey)));
        } catch {
          // Not a key this app can use.
        }
      }
      known.set(entry.email.toLowerCase(), fingerprints);
    }
  }
  return new Map(addresses.map((a) => [a.toLowerCase(), known.get(a.toLowerCase()) ?? []]));
}

/** The keyring, for decrypting and encrypting – only once the key is unlocked. */
export async function unlockedRing(): Promise<Keyring | undefined> {
  return e2e.unlocked ? keyring() : undefined;
}

/** Whether mail could be sent end-to-end encrypted from here at all. */
export function canEncrypt(jmap: Jmap): boolean {
  return e2e.available && !!e2e.unlocked && MAIL in jmap.session.capabilities;
}
