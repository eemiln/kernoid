// SPDX-License-Identifier: AGPL-3.0-or-later
// What is said of recovery codes for OpenPGP keys once a new one was kept and is put to use (KPR 0006, 4.2). Never that a
// code opens nothing, or can go: the page may know less than the server, and a mistake would cost the only way to a key.
// So it is the same whatever happened: keep them all.

import { JmapError } from "../errors.js";
import { t } from "../i18n.js";

const both = (): string => t("Keep the code just shown, and any older one, until a new one is in place.");

/** After the change. */
export const inPlace = (): string => t("Done. Keep the new recovery code. If you have an older one, please keep it, too: it may open earlier keys.");

/** After an error, whatever it was. */
export const notInPlace = (): string => `${both()} ${t("Load the page again to see which key is in use.")}`;

/** Before the login is asked for that the change needs, the question and its button; other errors need none. */
export function loginFor(failure: unknown): [question: string, action: string] | undefined {
  if (!(failure instanceof JmapError)) return undefined;
  if (failure.type === "loginRequired") return [`${t("Log in again? Your login has grown too old for this.")} ${both()}`, t("Log in again")];
  if (failure.type === "mfaRequired") return [`${t("Log in with the second factor? This needs it.")} ${both()}`, t("Continue")];
  return undefined;
}
