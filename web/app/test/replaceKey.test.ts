// SPDX-License-Identifier: AGPL-3.0-or-later
// Replacing the account's key (KPR 0006, 4.2 and 4.3), with the WebAssembly build and a server that keeps what it gets:
// what was encrypted to the earlier key stays readable, and a key somebody else put in its place is noticed.
import { Keyring } from "@kernoid/e2e";
import { beforeEach, describe, expect, it, vi } from "vitest";

import wasm from "../../e2e/dist/kernoid_e2e_bg.wasm?url&inline";

vi.mock("@kernoid/e2e", async (original) => {
  const module = await original<typeof import("@kernoid/e2e")>();
  const start = async () => module.initSync({ module: Uint8Array.from(atob(wasm.slice(wasm.indexOf(",") + 1)), (c) => c.charCodeAt(0)) });
  return { ...module, default: start };
});

import {
  addPasskey,
  base64,
  catchUp,
  closed,
  current,
  dropKey,
  e2e,
  importRecovered,
  type Key,
  library,
  lock,
  makeKey,
  OPENPGP,
  OTHER_KEY,
  passkeyHelps,
  refresh,
  removePasskey,
  setMail,
  unlockedRing,
  unlockWithCode,
  unlockWithPasskey,
  useCode,
  useKey,
  without,
} from "../src/e2e/e2e.svelte.js";
import { inPlace, loginFor, notInPlace } from "../src/e2e/kept.js";
import encryption from "../src/account/Encryption.svelte?raw";
import e2eSource from "../src/e2e/e2e.svelte.ts?raw";
import kept from "../src/e2e/kept.ts?raw";
import texts from "../src/i18n.ts?raw";
import { beforeRemoval } from "../src/e2e/ways.js";
import { explain, JmapError } from "../src/errors.js";
import type { Jmap } from "../src/jmap.js";

const ALICE = ["alice@x.example"];
const text = (data: Uint8Array) => new TextDecoder().decode(data);

/** Makes a key and uses it, as the page does once its code is kept. */
async function setup(jmap: Jmap): Promise<string> {
  const made = await makeKey("compatible", ALICE);
  await useKey(jmap, made);
  return made.code;
}

/** The server's keys, newest first. `refuse` says what a change ends with instead; `lose` that it is made and its answer lost. */
function server() {
  type Change = { create?: { key: Pick<Key, "publicKey" | "copies"> }; update?: Record<string, Record<string, Key["copies"][string] | null>> };
  const state = {
    keys: [] as Key[],
    mail: false,
    refuse: undefined as ((change: Change) => Error | undefined) | undefined,
    lose: false,
    offline: false,
    /** The browser sends a change again whose connection broke off: it gets the answer to the second, which is this or what the
     * server says. */
    /** What happens once a change is made. */
    after: undefined as (() => void) | undefined,
    twice: undefined as true | Error | undefined,
  };
  const version = () => JSON.stringify(state.keys);
  const set = async (using: string[], type: string, account: string, change: Change, extra: { ifInState?: string } = {}) => {
    const result = await once(using, type, account, change, extra);
    if (state.twice instanceof Error) throw state.twice;
    return state.twice ? once(using, type, account, change, extra) : result;
  };
  const jmap = {
    set,
    session: { capabilities: { [OPENPGP]: {} } },
    account: () => "alice",
    request: async () => {
      if (state.offline) throw new TypeError("Failed to fetch");
      return new Map([["s", [{ list: [{ mail: state.mail, policy: { recovery: false }, recoveryKey: null }] }]], ["k", [{ state: version(), list: structuredClone(state.keys) }]]]);
    },
  } as unknown as Jmap;
  async function once(_using: string[], type: string, _account: string, change: Change, extra: { ifInState?: string }) {
    if (type === "E2eSettings") return void (state.mail = (change.update!.singleton as unknown as { mail: boolean }).mail);
    if (extra.ifInState !== undefined && extra.ifInState !== version()) throw new JmapError("stateMismatch");
    const refused = state.refuse?.(change);
    if (refused) throw refused;
    const made = change.create?.key;
    if (made) {
      for (const key of state.keys) key.retired ??= "2026-12-27T10:00:00Z";
      const id = new Keyring().addPublic(Uint8Array.from(atob(made.publicKey), (c) => c.charCodeAt(0)));
      state.keys.unshift({ ...structuredClone(made), id, kind: "compatible", created: "2026-12-27T10:00:00Z", retired: null });
    }
    for (const [id, patch] of Object.entries(change.update ?? {})) {
      const key = state.keys.find((one) => one.id === id)!;
      for (const [path, copy] of Object.entries(patch)) {
        if (copy) key.copies[path.slice("copies/".length)] = copy;
        else delete key.copies[path.slice("copies/".length)];
      }
    }
    state.after?.();
    if (state.lose) throw new TypeError("Failed to fetch");
    return {};
  }
  return { state, jmap };
}

/** Something encrypted to the key in use, as others do it. */
function sealed(): Uint8Array {
  const others = new Keyring();
  const key = others.addPublic(Uint8Array.from(atob(current()!.publicKey), (c) => c.charCodeAt(0)));
  return others.encrypt(new TextEncoder().encode("the plan"), [key], undefined, false);
}

/** A passkey whose secret depends on the salt, as the PRF extension's does. */
function passkey(ids = ["AQID"]) {
  const rawId = Uint8Array.from([1, 2, 3]).buffer;
  const options = { publicKey: { challenge: "AAAA", rpId: "x.example", allowCredentials: ids.map((id) => ({ type: "public-key", id })) } };
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ options })));
  const get = async ({ publicKey }: { publicKey: { extensions: { prf: { eval?: { first: Uint8Array }; evalByCredential?: Record<string, { first: Uint8Array }> } } } }) => {
    const { prf } = publicKey.extensions;
    const salt = prf.eval?.first ?? prf.evalByCredential!.AQID!.first;
    return { rawId, getClientExtensionResults: () => ({ prf: { results: { first: salt.map((byte) => byte ^ 0xff).slice().buffer } } }) };
  };
  vi.stubGlobal("navigator", { ...navigator, credentials: { get } });
}

describe("replacing the key", () => {
  beforeEach(async () => {
    await library();
    await lock();
    e2e.keys = [];
    vi.unstubAllGlobals();
  });

  it("keeps readable what was encrypted to the one before, by the new code alone", async () => {
    const { jmap } = server();
    await refresh(jmap);
    await setup(jmap);
    const plan = sealed();
    const code = await setup(jmap);
    expect(text((await unlockedRing())!.decrypt(plan, []).data)).toBe("the plan");

    await lock();
    expect(await unlockedRing()).toBeUndefined();
    await unlockWithCode(code);
    expect(e2e.unlocked).toBe(current()!.id);
    expect(closed()).toEqual([]);
    expect(text((await unlockedRing())!.decrypt(plan, []).data)).toBe("the plan");
  });

  it("says so if somebody else did it, and leads back to one's own", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const old = await setup(jmap);
    const plan = sealed();
    await lock();
    // Another key, whose code only its maker has.
    const mallory = new Keyring();
    const foreign = mallory.generate("compatible", ALICE);
    await jmap.set([OPENPGP], "OpenPgpKey", "alice", { create: { key: { publicKey: base64(mallory.publicKey(foreign)), copies: { recovery: { protected: base64(mallory.protect(foreign, "theirs")), salt: null } } } } });
    await refresh(jmap);

    await expect(unlockWithCode(old)).rejects.toThrow(OTHER_KEY);
    expect(e2e.unlocked).toBeUndefined();
    const code = await setup(jmap);
    expect(state.keys.map((key) => !!key.retired)).toEqual([false, true, true]);
    expect(current()!.id).not.toBe(foreign);
    await lock();
    await unlockWithCode(code);
    expect(text((await unlockedRing())!.decrypt(plan, []).data)).toBe("the plan");
    expect(closed().map((key) => key.id)).toEqual([foreign]);
  });

  it("lets the same passkey unlock the new key, and the one before", async () => {
    const { jmap } = server();
    passkey();
    await refresh(jmap);
    await setup(jmap);
    await addPasskey(jmap);
    const plan = sealed();
    await lock();
    await unlockWithPasskey();
    await setup(jmap);
    await addPasskey(jmap);
    await lock();
    await unlockWithPasskey();
    expect(e2e.unlocked).toBe(current()!.id);
    expect(text((await unlockedRing())!.decrypt(plan, []).data)).toBe("the plan");
  });

  it("lets it unlock the new key also if the one before stayed closed", async () => {
    const { jmap } = server();
    passkey();
    await refresh(jmap);
    await setup(jmap);
    await addPasskey(jmap);
    await lock();
    await setup(jmap);
    await addPasskey(jmap);
    await lock();
    await unlockWithPasskey();
    expect(e2e.unlocked).toBe(current()!.id);
  });

  it("leaves the key as it was when the server refuses, and says what to do", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const code = await setup(jmap);
    const before = current()!.id;
    const refusal = new JmapError("loginRequired", "a recent login is needed");
    state.refuse = () => refusal;
    await expect(setup(jmap)).rejects.toBe(refusal);
    expect(explain(refusal)).toEqual({ text: "Log in again first." });
    expect(explain(new JmapError("mfaRequired", "x"))).toEqual({ text: "This needs a second factor." });
    expect(e2e.unlocked).toBe(before);
    await lock();
    await unlockWithCode(code);
    expect(e2e.unlocked).toBe(before);
  });

  it("changes nothing before the new code is kept", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const old = await setup(jmap);
    const before = JSON.stringify(state.keys);
    const made = await makeKey("compatible", ALICE);
    expect(JSON.stringify(state.keys)).toBe(before);
    // The page is left here, or the person does not want it: the old code still opens the key.
    await dropKey(made);
    await lock();
    await refresh(jmap);
    await unlockWithCode(old);
    expect(e2e.unlocked).toBe(current()!.id);

    // The same with a key set in from a file.
    const armored = new TextEncoder().encode((await unlockedRing())!.exportSecret(current()!.id));
    const code = await importRecovered(armored);
    expect(JSON.stringify(state.keys)).toBe(before);
    await useCode(jmap, code);
    await lock();
    await expect(unlockWithCode(old)).rejects.toThrow();
    await unlockWithCode(code);
  });

  it("knows a new key whose answer was lost", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    state.lose = true;
    const code = await setup(jmap);
    expect(e2e.unlocked).toBe(current()!.id);
    await lock();
    await unlockWithCode(code);
  });

  it("throws the error, if it cannot ask either", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const made = await makeKey("compatible", ALICE);
    state.lose = state.offline = true;
    await expect(useKey(jmap, made)).rejects.toThrow("Failed to fetch");
  });

  it("does not take a request that never arrived for a new key", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    state.refuse = () => new TypeError("Failed to fetch");
    await expect(setup(jmap)).rejects.toThrow("Failed to fetch");
    expect(e2e.unlocked).toBeUndefined();
  });

  it("says that the earlier key still needs its old code, and tries again", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const old = await setup(jmap);
    const first = current()!.id;
    state.refuse = (change) => (change.update ? new JmapError("serverFail") : undefined);
    const code = await setup(jmap);
    expect(e2e.unlocked).toBe(current()!.id);
    expect(e2e.behind).toEqual([first]);
    await expect(catchUp(jmap)).rejects.toThrow("serverFail");
    expect(e2e.behind).toEqual([first]);
    state.refuse = undefined;
    await catchUp(jmap);
    expect(e2e.behind).toEqual([]);
    await lock();
    await unlockWithCode(code);
    expect(e2e.opened).toEqual([first]);
    await lock();
    await expect(unlockWithCode(old)).rejects.toThrow();
  });

  it("does not replace a key the page has not seen", async () => {
    const { jmap } = server();
    await refresh(jmap);
    const stale = await makeKey("compatible", ALICE);
    await setup(jmap);
    const elsewhere = current()!.id;
    await expect(useKey(jmap, stale)).rejects.toThrow("stateMismatch");
    await refresh(jmap);
    expect(current()!.id).toBe(elsewhere);
  });

  it("notices that its key was replaced elsewhere", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    await setup(jmap);
    const first = current()!.id;
    state.keys[0]!.retired = "2026-12-27T11:00:00Z";
    await refresh(jmap);
    expect([e2e.unlocked, e2e.opened]).toEqual([undefined, [first]]);
  });

  it("opens an earlier key with a passkey of its own, too", async () => {
    const { state, jmap } = server();
    passkey();
    await refresh(jmap);
    await setup(jmap);
    await addPasskey(jmap);
    const plan = sealed();
    await lock();
    // Replaced while closed: the passkey has a copy of each key, with salts of their own.
    await setup(jmap);
    await addPasskey(jmap);
    await lock();
    await unlockWithPasskey();
    expect(e2e.unlocked).toBe(current()!.id);
    expect([closed().length, passkeyHelps()]).toEqual([1, true]);
    await unlockWithPasskey();
    expect([closed().length, passkeyHelps()]).toEqual([0, false]);
    expect(text((await unlockedRing())!.decrypt(plan, []).data)).toBe("the plan");

    // A key in use that no passkey opens: that of somebody else, say.
    delete state.keys[0]!.copies[Object.keys(state.keys[0]!.copies).find((label) => label.startsWith("passkey:"))!];
    await lock();
    await refresh(jmap);
    expect(passkeyHelps()).toBe(true);
    await expect(unlockWithPasskey()).rejects.toThrow(OTHER_KEY);
  });

  it("takes a passkey from every key, and knows what nothing opens then", async () => {
    const { state, jmap } = server();
    passkey();
    await refresh(jmap);
    await setup(jmap);
    await addPasskey(jmap);
    await setup(jmap);
    await addPasskey(jmap);
    const [now, first] = state.keys;
    const label = Object.keys(now!.copies).find((one) => one.startsWith("passkey:"))!;
    expect(without(label).lost).toEqual([]);
    expect(without(label).byCode.length).toBe(2);
    delete first!.copies.recovery;
    // The organisation's copy of an earlier key helps nobody.
    first!.copies.tenant = { protected: "", salt: null };
    await refresh(jmap);
    expect(without(label).lost.map((key) => key.id)).toEqual([first!.id]);
    await removePasskey(jmap, label);
    expect(state.keys.every((key) => !(label in key.copies))).toBe(true);
  });

  it.each([true, new JmapError("loginRequired"), new JmapError("alreadyExists"), new JmapError("unauthenticated"), new JmapError("serverFail"), new Error("502")] as const)(
    "knows what a request did that the browser sent twice (%s)",
    async (twice) => {
      const { state, jmap } = server();
      passkey();
      await refresh(jmap);
      const old = await setup(jmap);
      const first = current()!.id;
      state.twice = twice;

      // Replaced: the new code opens both.
      const second = await setup(jmap);
      expect(e2e.unlocked).toBe(current()!.id);
      expect([current()!.id === first, e2e.behind]).toEqual([false, []]);
      await lock();
      await unlockWithCode(second);
      expect([e2e.unlocked, e2e.opened]).toEqual([current()!.id, [first]]);
      await lock();
      await expect(unlockWithCode(old)).rejects.toThrow();

      // A key set in from a file.
      const { state: other, jmap: elsewhere } = server();
      await lock();
      await refresh(elsewhere);
      const before = await setup(elsewhere);
      const own = new TextEncoder().encode((await unlockedRing())!.exportSecret(current()!.id));
      other.twice = twice;
      const code = await importRecovered(own);
      await useCode(elsewhere, code);
      await lock();
      await unlockWithCode(code);
      await expect(unlockWithCode(before)).rejects.toThrow();

      // Passkeys and mail: no error for what was done.
      await addPasskey(elsewhere);
      const label = Object.keys(current()!.copies).find((one) => one.startsWith("passkey:"))!;
      await removePasskey(elsewhere, label);
      expect(current()!.copies[label]).toBeUndefined();
      await setMail(elsewhere, true);
      expect(e2e.settings?.mail).toBe(true);
    },
  );

  describe("says of no code that it is worth nothing", () => {
    // In both languages; what is said of codes for logging in is another matter: the server does replace those.
    const WORTHLESS = /opens? nothing|no longer opens?|not needed|throw|worthless|nothing (was|is) changed|öffne[tn]? (danach |dann )?(nichts|nicht mehr)|nicht mehr gebraucht|wertlos|werfen|wegwerfen|nichts geändert/i;
    const faults: [string, (state: ReturnType<typeof server>["state"]) => void][] = [
      ["no fault", () => undefined],
      // F1: the change is made, and nothing can be read after it.
      ["reading fails afterwards", (state) => (state.after = () => (state.offline = true))],
      ["the answer is lost", (state) => (state.lose = true)],
      ["the answer is lost, and reading fails", (state) => ((state.lose = true), (state.after = () => (state.offline = true)))],
      ["sent twice", (state) => (state.twice = true)],
      ["only the earlier copies fail", (state) => (state.refuse = (change) => (change.create ? undefined : new JmapError("serverFail")))],
      ...["stateMismatch", "loginRequired", "mfaRequired", "forbidden", "alreadyExists", "serverFail", "unauthenticated"].flatMap((type): (typeof faults)[number][] => [
        [`refused: ${type}`, (state) => (state.refuse = () => new JmapError(type))],
        [`sent twice: ${type}`, (state) => (state.twice = new JmapError(type))],
      ]),
      ["never sent", (state) => (state.refuse = () => new TypeError("Failed to fetch"))],
    ];

    it.each(faults)("%s", async (_name, fault) => {
      for (const [open, earlier] of [[true, 1], [false, 1], [false, 0]] as const) {
        for (const flow of ["replace", "set in"]) {
          const { state, jmap } = server();
          await lock();
          await refresh(jmap);
          for (let i = 0; i <= earlier; i++) await setup(jmap);
          const armored = new TextEncoder().encode((await unlockedRing())!.exportSecret(current()!.id));
          if (!open) await lock();
          const said: string[] = [];
          const change =
            flow === "replace"
              ? await makeKey("compatible", ALICE).then((made) => () => useKey(jmap, made))
              : await importRecovered(armored).then((code) => () => useCode(jmap, code));
          fault(state);
          try {
            await change();
            said.push(inPlace());
          } catch (failure) {
            said.push(notInPlace(), ...(loginFor(failure) ?? []), explain(failure).text);
          }
          expect(said[0]).toMatch(/keep .*older one/i);
          for (const text of said) expect(text).not.toMatch(WORTHLESS);
        }
      }
    }, 60_000);

    it("nor in any text of the page", () => {
      const page = encryption + kept + e2eSource;
      const used = [...page.matchAll(/(?:\bt\(|Error\(\s*|const \w+ =\s*)"([^"]+)"/g)].map((match) => match[1]!);
      expect(used.length).toBeGreaterThan(50);
      const about = used.filter((text) => WORTHLESS.test(text));
      expect(about).toEqual([]);
      const german = used.flatMap((text) => [...texts.matchAll(/^ {2}"?(.+?)"?: "(.*)",$/gm)].filter((line) => line[1] === text).map((line) => line[2]!));
      expect(german.length).toBeGreaterThan(40);
      expect(german.filter((text) => WORTHLESS.test(text))).toEqual([]);
    });
  });

  it("puts the code of a key set in from a file on the earlier keys that are open", async () => {
    const { jmap } = server();
    await refresh(jmap);
    await setup(jmap);
    const first = current()!.id;
    const both = await setup(jmap);
    const armored = new TextEncoder().encode((await unlockedRing())!.exportSecret(current()!.id));
    // The earlier key is not open: the old code is the only way to it.
    await lock();
    let code = await importRecovered(armored);
    await useCode(jmap, code);
    await unlockWithCode(both).catch(() => undefined);
    expect(e2e.opened).toEqual([first]);
    code = await importRecovered(armored);
    await useCode(jmap, code);
    await lock();
    await unlockWithCode(code);
    expect(e2e.opened).toEqual([first]);
    await lock();
    await expect(unlockWithCode(both)).rejects.toThrow();
  });

  it("says what a passkey for logging in unlocks, before it is removed from the account", async () => {
    const { state, jmap } = server();
    passkey();
    await refresh(jmap);
    await setup(jmap);
    expect(await beforeRemoval(jmap)).toMatchObject({ note: "", details: [] });
    await addPasskey(jmap);
    const id = current()!.id.slice(0, 16);
    const byCode = `The key ${id}… is then opened by its recovery code alone. Be sure that you have it.`;
    // The page has not read the keys yet.
    e2e.keys = [];
    const one = await beforeRemoval(jmap);
    expect(one).toMatchObject({ note: "It then unlocks none of your keys for end-to-end encryption either.", details: [byCode] });

    // One of several: which one it was is known afterwards.
    passkey(["AQID", "BAUG"]);
    const several = await beforeRemoval(jmap);
    expect(several.note).toMatch(/cannot be told here. In that case:$/);
    expect(several.details).toEqual([byCode]);
    passkey(["AQID"]);
    await several.after();
    expect(Object.keys(state.keys[0]!.copies).length).toBe(2);
    passkey(["BAUG"]);
    await several.after();
    expect(Object.keys(state.keys[0]!.copies)).toEqual(["recovery"]);

    // A passkey that is not the account's any more is no way left.
    passkey();
    await addPasskey(jmap);
    state.keys[0]!.copies["passkey:gone"] = { protected: "", salt: "" };
    delete state.keys[0]!.copies.recovery;
    expect((await beforeRemoval(jmap)).details[0]).toContain("Nothing else opens your key");

    state.offline = true;
    expect((await beforeRemoval(jmap)).note).toContain("could not be looked up");
  });

  it("has mail encrypted only to a key that is open here", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    await setup(jmap);
    await lock();
    await expect(setMail(jmap, true)).rejects.toThrow("locked");
    expect(state.mail).toBe(false);
    await refresh(jmap);
    state.mail = true;
    await setMail(jmap, false);
    expect(state.mail).toBe(false);
  });

  it("wrong codes open nothing", async () => {
    const { jmap } = server();
    await refresh(jmap);
    await setup(jmap);
    await lock();
    await expect(unlockWithCode((await library()).recoveryCode())).rejects.toThrow();
    expect(e2e.unlocked).toBeUndefined();
  });
});
