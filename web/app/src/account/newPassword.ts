// SPDX-License-Identifier: AGPL-3.0-or-later
// What changing one's password says it ends besides the other sessions, before and after.
import { t } from "../i18n.js";

/** The box for app passwords, with the names of the programs and devices; `undefined` names: not known. */
export function devicesText(names: readonly string[] | undefined): string {
  return names && names.length > 0
    ? t("Mail programs and other devices: {names}", { names: names.join(", ") })
    : t("Mail programs and other devices");
}

/** What has ended, and what somebody may still be logged in with; `devices` is undefined where there are none. */
export function changedText(ended: { apps: boolean; devices: boolean | undefined }): string {
  return [
    t("Password changed – your other sessions have ended."),
    ended.apps ? t("Your apps are logged out.") : t("Your apps stay logged in."),
    ...(ended.devices === undefined
      ? []
      : [ended.devices ? t("Mail programs and other devices need a new app password.") : t("Mail programs and other devices stay logged in.")]),
  ].join(" ");
}
