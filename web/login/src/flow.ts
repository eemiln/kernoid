// SPDX-License-Identifier: AGPL-3.0-or-later
// Answering an OpenID Connect auth request: kernoid sends the browser to /login?authRequest=<id>; this page logs the
// person in – honouring prompt and max_age – and finishes the request, which sends the browser back to the
// application. Where the answer goes to a program on this device (`confirmation`), any program there may have asked
// (RFC 8252, 8.6): the person is told which application it is said to be and goes on – or logs in – knowing that; the
// session in the browser alone never does, and kernoid refuses it.

import { type AuthRequest, type DeclineReason, type KernoidError } from "@kernoid/sdk";

import { unknownScopes } from "../../foreign.js";
import { showLogin, showSecondFactor, showSetup } from "./factors.js";
import { t, when } from "./i18n.js";
import { show } from "./screen.svelte.js";
import Choice from "./screens/Choice.svelte";
import { client, currentSession } from "./session.js";

export async function answer(id: string): Promise<void> {
  let request: AuthRequest;
  try {
    request = await client.authRequest(id);
  } catch (error) {
    if ((error as KernoidError).kind !== "not-found") throw error;
    show(Choice, { title: t("This login has expired"), notice: { text: t("Go back to the application and start again."), kind: "info" } });
    return;
  }
  const decline = async (reason: DeclineReason) => window.location.assign(await client.declineAuthRequest(id, reason));
  const cancel = () => decline("access_denied");
  const silent = request.prompt.includes("none");
  const session = await currentSession();

  // prompt=none: only an existing session that needs nothing more.
  if (silent && !session) return decline("login_required");

  // Whoever logs in on a page that names the application and says when not to has confirmed the login.
  let confirmed = false;
  const login = (notice: string) =>
    showLogin(loggedIn, {
      cancel,
      authRequest: id,
      notice,
      ...(request.confirmation ? { confirmation: confirmation(request), ...foreign(request) } : {}),
      ...(session ? { address: session.account.address } : {}),
    });

  // Within the tenant's grace period, someone without a second factor is offered to set one up – once.
  let offered = silent;

  async function loggedIn(): Promise<void> {
    confirmed = request.confirmation;
    return finish();
  }

  async function finish(consent = false): Promise<void> {
    if (!offered) {
      offered = true;
      const due = (await client.secondFactors().catch(() => undefined))?.setup_due;
      if (due) {
        const relogin = () => login(t("Log in again to set up a second factor."));
        return show(Choice, {
          title: t("Set up a second factor"),
          notice: { text: t("Your organisation requires a second factor. Until {date} you can log in without one.", { date: when(due, false) }), kind: "info" },
          actions: [
            { label: t("Set it up now"), run: async () => showSetup(() => finish(consent), relogin), kind: "primary" },
            { label: t("Later"), run: () => finish(consent), kind: "link" },
          ],
        });
      }
    }
    try {
      window.location.assign(await client.finishAuthRequest(id, { consent, confirmed }));
    } catch (error) {
      const kind = (error as KernoidError).kind;
      if (silent) return decline(silentError(kind));
      if (kind === "consent-required") return askConsent(request, accept, cancel);
      if (kind === "confirmation-required") return askWhoGoesOn();
      if (kind === "login-required") return login(t("{application} asks you to log in again.", { application: request.application }));
      if (kind === "mfa-required") return showSecondFactor(() => finish(consent), () => login(t("Log in again to set up a second factor.")));
      if (kind === "forbidden") return refused(request, cancel);
      throw error;
    }
  }

  async function accept(): Promise<void> {
    confirmed = request.confirmation;
    return finish(true);
  }

  /** The person goes on with the account logged in, with another one, or not at all. */
  async function askWhoGoesOn(): Promise<void> {
    const account = (await client.session()).account;
    show(Choice, {
      title: t("Continue to {application}", { application: request.application }),
      ...(request.confirmation ? { notice: { text: confirmation(request), kind: "info" as const }, deliberate: true, ...foreign(request) } : {}),
      text: t("You are logged in as {name} ({address}).", { name: account.display_name, address: account.address }),
      actions: [
        { label: t("Continue as {name}", { name: account.display_name }), run: loggedIn, kind: "primary" },
        {
          label: t("Use another account"),
          run: async () => {
            await client.logout().catch(() => undefined);
            login(t("Log in to continue to {application}.", { application: request.application }));
          },
        },
        { label: t("Cancel"), run: cancel, kind: "link" },
      ],
    });
  }

  if (!session || request.prompt.includes("login")) {
    if (session && request.prompt.includes("login")) {
      await client.logout().catch(() => undefined);
    }
    return login(t("Log in to continue to {application}.", { application: request.application }));
  }
  if (request.prompt.includes("select_account")) return askWhoGoesOn();
  return finish();
}

/** Said wherever a login for a program on this device may go on: which application it is said to be, what it gets, and
 * when not to. */
function confirmation(request: AuthRequest): string {
  const { application, scopes } = request;
  const asks = scopes.includes("offline_access")
    ? t("{application} on this device gets lasting access to {access}.", { application, access: access(scopes) })
    : t("{application} on this device gets access to {access}.", { application, access: access(scopes) });
  const doubt = t("This server cannot check whether the program really is {application}.", { application });
  return `${asks} ${doubt} ${t("Only continue if you started this login yourself.")}`;
}

/** The scopes kernoid does not know, said apart from what it says itself: the application made them up. */
function foreign(request: AuthRequest): { aside?: string } {
  const others = unknownScopes(request.scopes, (name) => t("“{name}”", { name }));
  if (!others) return {};
  const aside = others.more > 0
    ? t("The application also asks for {names} and {count} more. This server does not know what that means.", { names: others.names, count: others.more })
    : t("The application also asks for {names}. This server does not know what that means.", { names: others.names });
  return { aside };
}

/** What the scopes open, in a few words; who the person is goes without saying where there is more. */
function access(scopes: string[]): string {
  const has = (scope: string) => scopes.includes(scope);
  const opened = [
    ...(has("urn:kernoid:data") ? [t("your mail, calendars, contacts and files")] : has("mail") ? [t("your mail")] : []),
    ...(has("urn:kernoid:data:tasks") ? [t("your tasks")] : []),
  ];
  return opened.length > 0 ? opened.join(", ") : t("your name and email address");
}

function silentError(kind: string): DeclineReason {
  if (kind === "login-required") return "login_required";
  if (kind === "consent-required") return "consent_required";
  if (kind === "mfa-required" || kind === "confirmation-required") return "interaction_required";
  return "access_denied";
}

/** What a scope means, for the person asked; those kernoid does not know are said apart (`foreign`). */
function describeScope(scope: string): string | null {
  switch (scope) {
    case "openid":
      return t("Know who you are");
    case "profile":
      return t("See your name");
    case "email":
      return t("See your email address");
    case "offline_access":
      return t("Stay connected while you are not logged in");
    case "mail":
      return t("Read and send your email (IMAP, SMTP)");
    case "urn:kernoid:data":
      return t("Use your mail, calendars, contacts and files");
    case "urn:kernoid:data:tasks":
      return t("Use your tasks and task lists");
    case "urn:kernoid:project:roles":
      return t("See your roles in this application");
    default:
      return null;
  }
}

/** The application needs the person's agreement: show what it asks for. */
function askConsent(request: AuthRequest, accept: () => Promise<void>, cancel: () => Promise<void>): void {
  const items = request.scopes.map(describeScope).filter((text): text is string => text !== null);
  show(Choice, {
    title: t("Allow {application}?", { application: request.application }),
    ...(request.confirmation ? { notice: { text: confirmation(request), kind: "info" as const }, deliberate: true } : {}),
    ...foreign(request),
    ...(items.length > 0 ? { text: t("{application} asks to:", { application: request.application }), items } : {}),
    note: t("You can withdraw this on your account page at any time."),
    actions: [
      { label: t("Allow"), run: accept, kind: "primary" },
      { label: t("Cancel"), run: cancel, kind: "link" },
    ],
  });
}

function refused(request: AuthRequest, cancel: () => Promise<void>): void {
  show(Choice, {
    title: t("Not allowed"),
    notice: { text: t("This account may not use {application}.", { application: request.application }) },
    actions: [
      {
        label: t("Use another account"),
        run: async () => {
          await client.logout().catch(() => undefined);
          window.location.reload();
        },
        kind: "primary",
      },
      { label: t("Back to the application"), run: cancel, kind: "link" },
    ],
  });
}
