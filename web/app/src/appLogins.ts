// SPDX-License-Identifier: AGPL-3.0-or-later
// Logins of apps – kernoid's own and others – as the account page and the administration show them.
import { unknownScopes } from "../../foreign.js";
import { t } from "./i18n.js";

/** What an app reaches, in a few words, from the scopes it asked for. */
export function access(scopes: readonly string[]): string {
  const has = (scope: string) => scopes.includes(scope);
  const reached = [
    ...(has("urn:kernoid:data") ? [t("mail, calendars, tasks, contacts and files")] : has("mail") ? [t("mail")] : []),
    ...(has("urn:kernoid:data:tasks") && !has("urn:kernoid:data") ? [t("tasks")] : []),
  ];
  const said = reached.length > 0 ? reached.join(", ") : t("name and email address");
  const others = unknownScopes(scopes, (name) => t("“{name}”", { name }));
  if (!others) return said;
  // The application made these up: apart from what kernoid says itself.
  return others.more > 0
    ? t("{access}. Unknown here: {names} and {count} more", { access: said, names: others.names, count: others.more })
    : t("{access}. Unknown here: {names}", { access: said, names: others.names });
}
