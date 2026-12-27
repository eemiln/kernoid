// SPDX-License-Identifier: AGPL-3.0-or-later
// What an app reaches is said in plain words, and nothing it reaches is left out.
import { expect, it } from "vitest";

import { access } from "../src/appLogins.js";

it("kernoid's own app reaches everything", () => {
  expect(access(["openid", "profile", "email", "offline_access", "urn:kernoid:data"])).toBe("mail, calendars, tasks, contacts and files");
});

it("less is said as less", () => {
  expect(access(["openid", "mail"])).toBe("mail");
  expect(access(["openid", "urn:kernoid:data:tasks"])).toBe("tasks");
  expect(access(["openid", "offline_access"])).toBe("name and email address");
});

it("one without words is shown apart, short, and not as a sentence", () => {
  expect(access(["openid", "mail", "todo.write", "urn:kernoid:tenant:id:1"])).toBe("mail. Unknown here: “todo.write”");
  expect(access(["mail", "a\u202eb", "2", "3", "4"])).toBe("mail. Unknown here: “a�b”, “2”, “3” and 1 more");
});
