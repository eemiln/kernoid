// SPDX-License-Identifier: AGPL-3.0-or-later
// What the person is told before a passkey is taken away that may unlock keys (KPR 0006, 4.2).

import { t } from "../i18n.js";
import type { Jmap } from "../jmap.js";
import { e2e, type Key, passkeyLabels, passkeysOf, refresh, removePasskey, without } from "./e2e.svelte.js";

const short = (key: Key): string => `${key.id.slice(0, 16)}…`;

/** Line by line, what is left to open the keys. */
export function waysLeft({ lost, byCode }: { lost: Key[]; byCode: Key[] }): string[] {
  return [
    ...lost.map((key) =>
      key.retired
        ? t("Nothing else opens your earlier key {key}: what is encrypted to it is lost to you for good.", { key: short(key) })
        : t("Nothing else opens your key {key}: what is encrypted to it is lost to you for good. Add another way first.", { key: short(key) }),
    ),
    ...byCode.map((key) => t("The key {key} is then opened by its recovery code alone. Be sure that you have it.", { key: short(key) })),
  ];
}

/** Before a passkey for logging in is removed from the account, which then unlocks no key either: what to say of that, and what
 * takes its copies away once it is gone. The server does not tell which of several passkeys has which copies: then it is said of
 * each that has some, and the one that was taken is known by its absence afterwards. */
export async function beforeRemoval(jmap: Jmap): Promise<{ note: string; details: string[]; after: () => Promise<void> }> {
  const nothing = { note: "", details: [], after: async () => undefined };
  let before: string[];
  try {
    await refresh(jmap);
    if (!e2e.available || e2e.keys.every((key) => passkeysOf(key).length === 0)) return nothing;
    before = await passkeyLabels();
  } catch {
    return { ...nothing, note: t("It could not be looked up whether this passkey unlocks your keys for end-to-end encryption. If it does, be sure that you have your recovery code.") };
  }
  const having = before.filter((label) => e2e.keys.some((key) => key.copies[label]));
  if (having.length === 0) return nothing;
  const lines = having.flatMap((label) => waysLeft(without(label, before)));
  const details = [...new Set(lines)];
  const which = t("If it is one that unlocks your keys for end-to-end encryption, it no longer does. Which one that is cannot be told here.");
  return {
    note: before.length === 1 ? t("It then unlocks none of your keys for end-to-end encryption either.") : details.length > 0 ? `${which} ${t("In that case:")}` : which,
    details,
    after: async () => {
      const left = before.length === 1 ? [] : await passkeyLabels();
      for (const label of having) if (!left.includes(label)) await removePasskey(jmap, label);
    },
  };
}
