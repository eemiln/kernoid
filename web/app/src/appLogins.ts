// SPDX-License-Identifier: AGPL-3.0-or-later
// Logins of apps – kernoid's own and others – as the account page and the administration show them.
import { t } from "./i18n.js";

/** What an app reaches, in a few words, from the scopes it asked for. */
export function access(scopes: readonly string[]): string {
  const has = (scope: string) => scopes.includes(scope);
  const known = ["openid", "profile", "email", "offline_access", "mail", "urn:kernoid:data", "urn:kernoid:data:tasks", "urn:kernoid:project:roles"];
  const reached = [
    ...(has("urn:kernoid:data") ? [t("mail, calendars, tasks, contacts and files")] : has("mail") ? [t("mail")] : []),
    ...(has("urn:kernoid:data:tasks") && !has("urn:kernoid:data") ? [t("tasks")] : []),
    // One this page has no words for is shown as it is.
    ...scopes.filter((scope) => !known.includes(scope) && !scope.startsWith("urn:kernoid:tenant:")),
  ];
  return reached.length > 0 ? reached.join(", ") : t("name and email address");
}
