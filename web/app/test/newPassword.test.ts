// SPDX-License-Identifier: AGPL-3.0-or-later
// Who changes their password reads which programs and devices it logs out, and what it did.
import { expect, it } from "vitest";

import { changedText, devicesText } from "../src/account/newPassword.js";

it("names the programs and devices", () => {
  expect(devicesText(["Thunderbird at home", "Phone"])).toBe("Mail programs and other devices: Thunderbird at home, Phone");
  expect(devicesText(undefined)).toBe("Mail programs and other devices");
});

it("says what ended, and what somebody may still be logged in with", () => {
  expect(changedText({ apps: false, devices: false })).toBe(
    "Password changed – your other sessions have ended. Your apps stay logged in. Mail programs and other devices stay logged in.",
  );
  expect(changedText({ apps: false, devices: undefined })).toBe("Password changed – your other sessions have ended. Your apps stay logged in.");
  expect(changedText({ apps: true, devices: true })).toBe(
    "Password changed – your other sessions have ended. Your apps are logged out. Mail programs and other devices need a new app password.",
  );
  expect(changedText({ apps: false, devices: true })).not.toContain("apps are");
});
