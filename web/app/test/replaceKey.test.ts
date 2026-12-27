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

import { addPasskey, base64, closed, current, e2e, type Key, library, lock, OPENPGP, OTHER_KEY, refresh, setup, unlockedRing, unlockWithCode, unlockWithPasskey } from "../src/e2e/e2e.svelte.js";
import { explain, JmapError } from "../src/errors.js";
import type { Jmap } from "../src/jmap.js";

const ALICE = ["alice@x.example"];
const text = (data: Uint8Array) => new TextDecoder().decode(data);

/** The server's keys, newest first; `refuse` is what it answers the next change with. */
function server() {
  const state = { keys: [] as Key[], refuse: undefined as JmapError | undefined };
  const jmap = {
    session: { capabilities: { [OPENPGP]: {} } },
    account: () => "alice",
    request: async () => new Map([["s", [{ list: [{ mail: false, policy: { recovery: false }, recoveryKey: null }] }]], ["k", [{ list: structuredClone(state.keys) }]]]),
    set: async (_using: string[], _type: string, _account: string, change: { create?: { key: Pick<Key, "publicKey" | "copies"> }; update?: Record<string, Record<string, Key["copies"][string]>> }) => {
      if (state.refuse) throw state.refuse;
      const made = change.create?.key;
      if (made) {
        for (const key of state.keys) key.retired ??= "2026-12-27T10:00:00Z";
        const id = new Keyring().addPublic(Uint8Array.from(atob(made.publicKey), (c) => c.charCodeAt(0)));
        state.keys.unshift({ ...structuredClone(made), id, kind: "compatible", created: "2026-12-27T10:00:00Z", retired: null });
      }
      for (const [id, patch] of Object.entries(change.update ?? {})) {
        const key = state.keys.find((one) => one.id === id)!;
        for (const [path, copy] of Object.entries(patch)) key.copies[path.slice("copies/".length)] = copy;
      }
      return {};
    },
  } as unknown as Jmap;
  return { state, jmap };
}

/** Something encrypted to the key in use, as others do it. */
function sealed(): Uint8Array {
  const others = new Keyring();
  const key = others.addPublic(Uint8Array.from(atob(current()!.publicKey), (c) => c.charCodeAt(0)));
  return others.encrypt(new TextEncoder().encode("the plan"), [key], undefined, false);
}

/** A passkey whose secret depends on the salt, as the PRF extension's does. */
function passkey() {
  const rawId = Uint8Array.from([1, 2, 3]).buffer;
  const options = { publicKey: { challenge: "AAAA", rpId: "x.example", allowCredentials: [{ type: "public-key", id: "AQID" }] } };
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
    await setup(jmap, "compatible", ALICE);
    const plan = sealed();
    const code = await setup(jmap, "compatible", ALICE);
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
    const old = await setup(jmap, "compatible", ALICE);
    const plan = sealed();
    await lock();
    // Another key, whose code only its maker has.
    const mallory = new Keyring();
    const foreign = mallory.generate("compatible", ALICE);
    await jmap.set([OPENPGP], "OpenPgpKey", "alice", { create: { key: { publicKey: base64(mallory.publicKey(foreign)), copies: { recovery: { protected: base64(mallory.protect(foreign, "theirs")), salt: null } } } } });
    await refresh(jmap);

    await expect(unlockWithCode(old)).rejects.toThrow(OTHER_KEY);
    expect(e2e.unlocked).toBeUndefined();
    const code = await setup(jmap, "compatible", ALICE);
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
    await setup(jmap, "compatible", ALICE);
    await addPasskey(jmap);
    const plan = sealed();
    await lock();
    await unlockWithPasskey();
    await setup(jmap, "compatible", ALICE);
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
    await setup(jmap, "compatible", ALICE);
    await addPasskey(jmap);
    await lock();
    await setup(jmap, "compatible", ALICE);
    await addPasskey(jmap);
    await lock();
    await unlockWithPasskey();
    expect(e2e.unlocked).toBe(current()!.id);
  });

  it("leaves the key as it was when the server refuses, and says what to do", async () => {
    const { state, jmap } = server();
    await refresh(jmap);
    const code = await setup(jmap, "compatible", ALICE);
    const before = current()!.id;
    state.refuse = new JmapError("loginRequired", "a recent login is needed");
    await expect(setup(jmap, "compatible", ALICE)).rejects.toBe(state.refuse);
    expect(explain(state.refuse)).toEqual({ text: "Log in again first." });
    expect(explain(new JmapError("mfaRequired", "x"))).toEqual({ text: "This needs a second factor." });
    expect(e2e.unlocked).toBe(before);
    await lock();
    await unlockWithCode(code);
    expect(e2e.unlocked).toBe(before);
  });

  it("wrong codes open nothing", async () => {
    const { jmap } = server();
    await refresh(jmap);
    await setup(jmap, "compatible", ALICE);
    await lock();
    await expect(unlockWithCode((await library()).recoveryCode())).rejects.toThrow();
    expect(e2e.unlocked).toBeUndefined();
  });
});
