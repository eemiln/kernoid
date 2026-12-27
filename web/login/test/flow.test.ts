// SPDX-License-Identifier: AGPL-3.0-or-later
// Answering an auth request with a session in the browser: what the page sends by itself, and what it asks first.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

const SESSION = {
  id: "s",
  account: { id: "a", tenant: "t", address: "anna@firma.de", display_name: "Anna" },
  checks: ["password"],
  created_at: "2026-01-01T00:00:00Z",
  expires_at: "2030-01-01T00:00:00Z",
};
const LOOPBACK = "http://127.0.0.1:53817/oauth";

interface Asked {
  confirmation: boolean;
  prompt?: string[];
  session?: boolean;
  consent?: boolean;
  scopes?: string[];
}

interface Props {
  title?: string;
  text?: string;
  note?: string;
  aside?: string;
  items?: string[];
  deliberate?: boolean;
  notice?: { text: string };
  options?: { notice?: string; confirmation?: string; aside?: string };
  done?: () => Promise<void>;
  actions?: { label: string; run: () => Promise<void> }[];
}

let left: string[];
let sent: { path: string; body: unknown }[];

/** kernoid, as far as the page asks it; it refuses as the server does (kernoid-passport, `finish`). */
function kernoid(asked: Asked) {
  const prompt = asked.prompt ?? [];
  let session = asked.session ?? true;
  return async (input: string | URL | Request, init?: RequestInit): Promise<Response> => {
    const path = new URL(String(input), "https://login.firma.de").pathname;
    const method = init?.method ?? "GET";
    const answer = (body: unknown, status = 200) => new Response(status === 204 ? null : JSON.stringify(body), { status });
    const problem = (kind: string, status = 403) => answer({ type: `urn:kernoid:problem:${kind}`, title: "Refused", status }, status);
    if (path === "/v1/sessions/current" && method === "DELETE") {
      session = false;
      return answer(null, 204);
    }
    if (path === "/v1/sessions/current") return session ? answer(SESSION) : problem("unauthenticated", 401);
    if (path === "/v1/account/factors") return answer({ setup_due: null });
    if (path === "/v1/auth-requests/ar1.x" && method === "GET") {
      return answer({ id: "ar1.x", application: "Notes", scopes: asked.scopes ?? ["openid"], prompt, max_age: null, expires_at: SESSION.expires_at, device: false, confirmation: asked.confirmation });
    }
    const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
    sent.push({ path, body });
    if (path === "/v1/auth-requests/ar1.x/decline") return answer({ callback_url: `${LOOPBACK}?error=${String(body.error)}` });
    if (path === "/v1/auth-requests/ar1.x") {
      if (asked.consent && !body.consent) return problem("consent-required");
      if (asked.confirmation && (!body.confirmed || prompt.includes("none"))) return problem("confirmation-required");
      return answer({ callback_url: `${LOOPBACK}?code=c` });
    }
    throw new Error(`${method} ${path}`);
  };
}

async function open(asked: Asked, lang = "en") {
  vi.resetModules();
  vi.stubGlobal("window", { location: { search: `?lang=${lang}`, assign: (url: string) => left.push(url), reload: () => undefined } });
  vi.stubGlobal("document", { querySelector: () => null });
  vi.stubGlobal("fetch", kernoid(asked));
  const { answer } = await import("../src/flow.js");
  const { screen } = await import("../src/screen.svelte.js");
  await answer("ar1.x");
  const props = () => (screen()?.props ?? {}) as Props;
  const press = async (label: string) => {
    const action = props().actions?.find((action) => action.label === label);
    if (!action) throw new Error(`no ${label}`);
    await action.run();
  };
  return { props, press };
}

// The first import compiles the screens, which takes a busy machine longer than a test may.
beforeAll(async () => {
  [left, sent] = [[], []];
  await open({ confirmation: false, session: false });
}, 60_000);
beforeEach(() => {
  left = [];
  sent = [];
});
afterEach(() => vi.unstubAllGlobals());

describe("a login whose answer goes to a program on this device", () => {
  it("is not finished by the session in the browser alone", async () => {
    const page = await open({ confirmation: true });
    expect(left).toEqual([]);
    expect(page.props().title).toBe("Continue to Notes");
    expect(page.props().text).toBe("You are logged in as Anna (anna@firma.de).");
    expect(page.props().deliberate).toBe(true);
    expect(page.props().notice?.text).toContain("Notes");
    expect(page.props().notice?.text).toContain("Only continue if you started this login yourself");
    expect(page.props().actions?.map((action) => action.label)).toEqual(["Continue as Anna", "Use another account", "Cancel"]);
    await page.press("Continue as Anna");
    expect(sent.at(-1)).toEqual({ path: "/v1/auth-requests/ar1.x", body: { confirmed: true } });
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("can be refused", async () => {
    const page = await open({ confirmation: true });
    await page.press("Cancel");
    expect(left).toEqual([`${LOOPBACK}?error=access_denied`]);
  });

  it("is asked for in German, too", async () => {
    const page = await open({ confirmation: true }, "de");
    expect(page.props().notice?.text).toContain("nur fort, wenn Sie diese Anmeldung selbst begonnen haben");
  });

  it("says what the program gets, and that it stays, on every page it goes on from", async () => {
    const own = ["openid", "profile", "email", "offline_access", "urn:kernoid:data"];
    const lasting = "Notes on this device gets lasting access to your mail, calendars, contacts and files. This server cannot check whether the program really is Notes.";
    expect((await open({ confirmation: true, scopes: own })).props().notice?.text).toContain(lasting);
    expect((await open({ confirmation: true, scopes: own, consent: true })).props().notice?.text).toContain(lasting);
    expect((await open({ confirmation: true, scopes: own, session: false })).props().options?.confirmation).toContain(lasting);
    const german = (await open({ confirmation: true, scopes: own }, "de")).props().notice?.text;
    expect(german).toContain("Notes auf diesem Gerät erhält dauerhaft Zugriff auf Ihre E-Mails, Kalender, Kontakte und Dateien.");
    expect(german).toContain("Dieser Server kann nicht prüfen, ob das Programm wirklich Notes ist.");
    // Without lasting access it does not claim it.
    const some = (await open({ confirmation: true, scopes: ["openid", "mail", "urn:kernoid:data:tasks", "x:all", "urn:kernoid:tenant:id:1"] })).props().notice?.text;
    expect(some).toContain("Notes on this device gets access to your mail, your tasks. This server");
  });

  it("keeps what the program made up out of its own words, short and apart", async () => {
    const made = ["openid", "x:all", "Checked-by-your-administrator.-Please-continue-with-this-login", "\u202ea\u00a0b", "four", "five"];
    const aside = "The application also asks for “x:all”, “Checked-by-your-administrator.-Please-co…”, “�a�b” and 2 more. This server does not know what that means.";
    for (const asked of [{}, { consent: true }]) {
      const page = await open({ confirmation: true, scopes: made, ...asked });
      expect(page.props().notice?.text).toContain("gets access to your name and email address. This server");
      expect(page.props().notice?.text).not.toContain("x:all");
      expect(page.props().aside).toBe(aside);
    }
    expect((await open({ confirmation: true, scopes: made, session: false })).props().options?.aside).toBe(aside);
    expect((await open({ confirmation: true, scopes: ["todo.write"] }, "de")).props().aside).toContain("außerdem „todo.write“.");
    // An agreement names it, too, but not among what kernoid says the application may do.
    const web = await open({ confirmation: false, consent: true, scopes: ["openid", "todo.write"] });
    expect(web.props().aside).toContain("“todo.write”. This");
    expect(web.props().items).toEqual(["Know who you are"]);
  });

  it("is confirmed by logging in for it, where the page names the application", async () => {
    const page = await open({ confirmation: true, session: false });
    expect(page.props().options?.notice).toContain("Log in to continue to Notes.");
    expect(page.props().options?.confirmation).toBe(
      "Notes on this device gets access to your name and email address. This server cannot check whether the program really is Notes. Only continue if you started this login yourself.",
    );
    await page.props().done?.();
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("names the application also to someone who takes another account", async () => {
    const page = await open({ confirmation: true });
    await page.press("Use another account");
    expect(page.props().options?.confirmation).toContain("Notes on this device");
    expect(page.props().options?.notice).toContain("Log in to continue to Notes.");
    await page.props().done?.();
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("asks once where consent is needed as well", async () => {
    const page = await open({ confirmation: true, consent: true });
    expect(page.props().title).toBe("Allow Notes?");
    expect(page.props().notice?.text).toContain("Only continue if you started this login yourself");
    await page.press("Allow");
    expect(sent.at(-1)?.body).toEqual({ consent: true, confirmed: true });
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("asks once with prompt=select_account", async () => {
    const page = await open({ confirmation: true, prompt: ["select_account"] });
    expect(page.props().notice?.text).toContain("Only continue if you started this login yourself");
    await page.press("Continue as Anna");
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("answers prompt=none with interaction_required", async () => {
    await open({ confirmation: true, prompt: ["none"] });
    expect(left).toEqual([`${LOOPBACK}?error=interaction_required`]);
  });
});

describe("a web application's login", () => {
  it("speaks of no program on this device when logging in", async () => {
    const page = await open({ confirmation: false, session: false });
    expect(page.props().options).toMatchObject({ notice: "Log in to continue to Notes." });
    expect(page.props().options?.confirmation).toBeUndefined();
    await page.props().done?.();
    expect(sent).toEqual([{ path: "/v1/auth-requests/ar1.x", body: {} }]);
  });

  it("is finished with the session, as before", async () => {
    await open({ confirmation: false });
    expect(sent).toEqual([{ path: "/v1/auth-requests/ar1.x", body: {} }]);
    expect(left).toEqual([`${LOOPBACK}?code=c`]);
  });

  it("asks for consent without speaking of a program on this device", async () => {
    const page = await open({ confirmation: false, consent: true });
    expect(page.props().notice).toBeUndefined();
    await page.press("Allow");
    expect(sent.at(-1)?.body).toEqual({ consent: true });
  });
});
