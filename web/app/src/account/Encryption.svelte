<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- End-to-end encryption of the account (KPR 0006): its key – made here, kept on the server only as protected
     copies –, how it is unlocked (passkeys, the recovery code), and whether mail is encrypted on arrival, as the
     tenant allows. Says what it costs: programs without OpenPGP cannot read encrypted mail, and a lost key means lost
     mail. -->
<script lang="ts">
  import { Download, KeyRound, Lock, ShieldCheck } from "../ui/icons.js";
  import Icon from "../ui/Icon.svelte";

  import { loaded, useJmap } from "../app.svelte.js";
  import Failure from "../Failure.svelte";
  import { counted, t } from "../i18n.js";
  import { JmapError } from "../errors.js";
  import { MAIL } from "../jmap.js";
  import { identities } from "../mail/model.js";
  import { factorLogin } from "../privacy/archive.js";
  import { waysLeft } from "../e2e/ways.js";
  import KeepCode from "../ui/KeepCode.svelte";
  import { guardLeaving } from "../ui/leaving.js";
  import { sure } from "../ui/sure.svelte.js";
  import { askForFactor, relogin } from "./account.js";
  import Unlock from "../e2e/Unlock.svelte";
  import {
    addPasskey,
    catchUp,
    closed,
    current,
    dropKey,
    e2e,
    exportSecret,
    importRecovered,
    lock,
    makeKey,
    oldCodeNeeded,
    passkeyLabels,
    passkeysOf,
    refresh,
    removePasskey,
    setMail,
    UNKNOWN,
    useCode,
    useKey,
    without,
  } from "../e2e/e2e.svelte.js";

  const jmap = useJmap();
  const hasMail = Boolean(jmap.session.primaryAccounts[MAIL]);
  const settingsLoad = loaded(() => refresh(jmap));
  let kind = $state<"pqc" | "compatible">("pqc");
  /** A new recovery code, until the person has kept it or does not want it. */
  let shown = $state.raw<{ code: string; details: string[]; action: string; answer: (kept: boolean) => void } | undefined>();
  /** What came of a code that was kept, where it is certain: it came to nothing, or it is the only one needed. */
  let outcome = $state<"worthless" | "done" | undefined>();
  /** The change a code is for is being made. */
  let saving = $state(false);
  let busy = $state(false);
  let error = $state<unknown>();
  let exported = $state<string | undefined>();

  async function run(action: () => Promise<unknown>): Promise<void> {
    busy = true;
    error = undefined;
    outcome = undefined;
    try {
      await action();
    } catch (failure) {
      // The login may have grown too old on the way.
      if (failure instanceof JmapError && failure.type === "loginRequired") return relogin();
      if (failure instanceof JmapError && failure.type === "mfaRequired") return askForFactor();
      error = failure;
    } finally {
      busy = false;
    }
  }

  /** Shows a new recovery code; whether the person has kept it. Nothing is changed before. */
  function keep(code: string, action: string, details: string[]): Promise<boolean> {
    return new Promise((resolve) => {
      const answer = (kept: boolean): void => {
        shown = undefined;
        resolve(kept);
      };
      shown = { code, details, action, answer };
    });
  }

  /** Makes the change a kept code is for, and says what the codes are worth then: that one opens nothing is said only where it is
   * certain. */
  async function withCode(change: () => Promise<void>, replaces: boolean): Promise<void> {
    saving = true;
    try {
      await change();
      if (replaces && !oldCodeNeeded()) outcome = "done";
    } catch (failure) {
      // `UNKNOWN` says itself what to do.
      if (failure instanceof Error && failure.message === UNKNOWN) throw failure;
      if (failure instanceof JmapError && ["loginRequired", "mfaRequired"].includes(failure.type)) {
        const question =
          failure.type === "loginRequired"
            ? t("Log in again? Your login has grown too old: nothing was changed, and the code just shown opens nothing. You get another one.")
            : t("Log in with the second factor? Without it nothing was changed, and the code just shown opens nothing. You get another one.");
        saving = false;
        if (!(await sure(question, t("Log in again"), { danger: false }))) return;
      } else outcome = "worthless";
      throw failure;
    } finally {
      saving = false;
    }
  }

  // While it is being made: who leaves now does not learn what became of it.
  $effect(() => {
    if (!saving) return undefined;
    return guardLeaving((target) => {
      void sure(t("Leave? The change is still being made. Keep the new recovery code and the old one until you have seen here which one opens your key."), t("Leave")).then((yes) => {
        if (yes) window.location.hash = target;
      });
      return true;
    });
  });

  /** The key names every address the account sends from. */
  async function newKey(): Promise<void> {
    const before = key?.id;
    // The page may be older than the last key: somebody made it elsewhere.
    await refresh(jmap);
    // Only the first key takes no recent login. Before the question, and before a key is made for nothing.
    if (e2e.keys.length > 0 && !(await factorLogin("#/account"))) return;
    const now = current();
    if (now) {
      const details = replacing();
      if (now.id !== before) details.unshift(t("This key was made elsewhere since you opened this page. Maybe you made it yourself, on another device."));
      if (!(await sure(t("Replace your key? Others encrypt to the new one from then on."), t("Replace my key"), { details }))) return;
    }
    // Without mail – calendars or files alone – it is named after the login.
    const own = jmap.session.primaryAccounts[MAIL];
    const addresses = own ? (await identities(jmap, own)).map((identity) => identity.email) : [];
    if (addresses.length === 0) addresses.push(jmap.session.username);
    const made = await makeKey(kind, [...new Set(addresses)]);
    if (!(await keep(made.code, now ? t("Replace my key") : t("Make my key"), oldCodes(true)))) return dropKey(made);
    await withCode(() => useKey(jmap, made), now !== undefined);
  }

  /** What the codes from before open once there is a new one: for a new key, or for the one in use. */
  function oldCodes(newKey: boolean): string[] {
    const open = (newKey && e2e.unlocked ? 1 : 0) + e2e.opened.length;
    const shut = (newKey && current()?.copies.recovery && !e2e.unlocked ? 1 : 0) + closed().filter((one) => one.copies.recovery).length;
    return [
      ...(open > 0 ? [newKey ? t("It opens your new key and the earlier ones that are unlocked here.") : t("It opens your key and the earlier ones that are unlocked here.")] : []),
      ...(shut > 0 ? [t("It does not open your earlier key that is not unlocked here. That one keeps its old recovery code: keep the old code, too.")] : []),
      ...(shut === 0 && (open > 0 || !newKey) ? [t("Your old recovery code is not needed any more then. Keep it until this page says so.")] : []),
    ];
  }

  async function setIn(file: File): Promise<void> {
    await refresh(jmap);
    const code = await importRecovered(new Uint8Array(await file.arrayBuffer()));
    if (await keep(code, t("Use this code"), oldCodes(false))) await withCode(() => useCode(jmap, code), true);
  }

  async function takePasskey(label: string): Promise<void> {
    await refresh(jmap);
    // Those that were removed from the account unlock nothing any more.
    const ways = without(label, await passkeyLabels().catch(() => undefined));
    if (ways.lost.some((one) => !one.retired)) throw new Error("This is the last way to unlock your key. Add another one first.");
    const details = waysLeft(ways);
    if (await sure(t("Remove this passkey? It then unlocks none of your keys, earlier ones included."), t("Remove"), { details })) await removePasskey(jmap, label);
  }

  /** What a new key in place of the one in use means for what was encrypted until now. */
  function replacing(): string[] {
    return [
      e2e.unlocked
        ? t("What is encrypted to your key now stays readable to you: your new recovery code opens the earlier key, too.")
        : t("Your key is not unlocked here. What is encrypted to it can be read afterwards only with its own recovery code or a passkey for it; without them it is lost to you. If you can, cancel and unlock it first."),
      t("Passkeys that unlock your key now do not unlock the new one: add them again."),
      t("You get a new recovery code first. Nothing changes before you have kept it."),
    ];
  }

  const key = $derived(current());
  const policy = $derived(e2e.settings?.policy);
  const passkeyCopies = $derived([...new Set(e2e.keys.flatMap(passkeysOf))]);
</script>

<svelte:window onbeforeunload={(event) => saving && event.preventDefault()} />

{#snippet makeForm()}
  <div class="stack">
    <label>
      <span>{t("Kind of key")}</span>
      <select bind:value={kind}>
        <option value="pqc">{t("Post-quantum (recommended)")}</option>
        <option value="compatible">{t("Compatible with older mail programs")}</option>
      </select>
    </label>
    <p class="muted small">
      {kind === "pqc"
        ? t("Also safe against mail recorded today being decrypted by quantum computers later. Many mail programs cannot use it yet.")
        : t("For correspondents whose programs know only older keys (GnuPG, many mail programs). Not safe against quantum computers later.")}
    </p>
    <div class="actions">
      <button type="button" class={key ? "" : "primary"} disabled={busy} onclick={() => void run(newKey)}><Icon icon={KeyRound} size={17} />{key ? t("Replace my key") : t("Make my key")}</button>
    </div>
  </div>
{/snippet}

{#snippet earlier()}
  {#if closed().length > 0}
    <p class="muted small">{t("You had another key before. Its recovery code or a passkey for it opens it here, so that you can read what was encrypted to it.")}</p>
    <Unlock />
  {/if}
{/snippet}

{#if e2e.available || settingsLoad.loading}
  <section>
    <h2>{t("End-to-end encryption")}</h2>
    <p class="muted">
      {hasMail
        ? t("With it, mail is stored so that only you can read it – not the operator, not {product}. Programs without OpenPGP can then no longer read that mail, and without your key it is lost.")
        : t("With it, you can make calendars, task lists and address books that only you and those you share them with can read – not the operator, not {product}. Without your key they are lost.")}
    </p>
    {#if policy?.recovery}
      <p class="notice">{t("Your organisation can recover your key: end to end then means you and your organisation.")}</p>
    {/if}
    {#if shown}
      <KeepCode
        title={t("Your recovery code")}
        action={shown.action}
        leave={[t("Do without this code? Nothing was changed, and the code opens nothing."), t("Do not use this code")]}
        onkept={() => shown?.answer(true)}
        onleave={() => shown?.answer(false)}
      >
        <p><code class="secret big">{shown.code}</code></p>
        <p>{t("Write it down or put it into your password manager. It is shown only now, and it is the only way back if you lose every passkey.")}</p>
        {#each shown.details as detail (detail)}<p class="muted small">{detail}</p>{/each}
      </KeepCode>
    {/if}
    {#if e2e.behind.length > 0 && !busy}
      <div class="notice stack" role="alert">
        <span>{t("Your new recovery code is in place, but does not open your earlier key yet. Until it does, keep the old code, too – also when you have left this page and it does not say so any more.")}</span>
        <button type="button" onclick={() => void run(() => catchUp(jmap))}>{t("Try again")}</button>
      </div>
    {/if}
    {#if !key && e2e.settings}
      {#if policy?.mail === "forbidden" && policy.vaults === "forbidden" && policy.collections === "forbidden"}
        <p class="muted">{t("Your organisation does not allow end-to-end encryption.")}</p>
      {:else}
        {@render earlier()}
        {@render makeForm()}
      {/if}
    {:else if key}
      <dl class="facts">
        <dt>{t("Key")}</dt>
        <dd><code>{key.id.slice(0, 16)}…</code> · {key.kind === "pqc" ? t("Post-quantum") : t("Compatible")}</dd>
        <dt>{t("On this page")}</dt>
        <dd>{e2e.unlocked ? t("Unlocked") : t("Locked")}</dd>
      </dl>
      {#if !e2e.unlocked}
        <Unlock />
        <details>
          <summary class="small">{t("Set in a recovered key")}</summary>
          <p class="muted small">{t("A key your organisation recovered, or one you kept as a file. You get a new recovery code.")}</p>
          <label class="button">
            {t("Choose the key file")}
            <input
              type="file"
              accept=".asc,.gpg,application/pgp-keys"
              hidden
              onchange={(event) => {
                const file = event.currentTarget.files?.[0];
                if (file) void run(() => setIn(file));
              }}
            />
          </label>
        </details>
      {:else}
        <div class="actions">
          <button type="button" disabled={busy} onclick={() => void run(() => addPasskey(jmap))}><Icon icon={KeyRound} size={17} />{t("Unlock with a passkey from now on")}</button>
          <button type="button" disabled={busy} onclick={() => void run(async () => (exported = await exportSecret()))}><Icon icon={Download} size={17} />{t("Show my secret key")}</button>
          <button type="button" class="quiet" onclick={() => void lock()}><Icon icon={Lock} size={17} />{t("Lock")}</button>
        </div>
        {@render earlier()}
      {/if}
      {#if passkeyCopies.length > 0}
        <p class="muted small">{counted(passkeyCopies.length, "One passkey unlocks your keys.", "{count} passkeys unlock your keys, earlier ones included.")}</p>
        <ul class="plain">
          {#each passkeyCopies as label (label)}
            <li class="row"><span class="muted small">{label.slice(8, 20)}…</span><button type="button" class="quiet small" onclick={() => void run(() => takePasskey(label))}>{t("Remove")}</button></li>
          {/each}
        </ul>
      {/if}
      {#if exported}
        <textarea readonly rows={6} class="secret">{exported}</textarea>
        <p class="muted small">{t("Anyone with this text can read your mail. Keep it only where only you can.")}</p>
      {/if}
      {#if hasMail && policy && policy.mail !== "forbidden"}
        <label class="inline">
          <input
            type="checkbox"
            checked={e2e.settings?.mail ?? false}
            disabled={busy || (e2e.settings?.mail ? policy.mail === "required" : !e2e.unlocked)}
            onchange={(event) => {
              const box = event.currentTarget;
              void run(() => setMail(jmap, box.checked)).then(() => (box.checked = e2e.settings?.mail ?? false));
            }}
          />
          <span><Icon icon={ShieldCheck} size={16} /> {t("Encrypt my mail as it arrives")}</span>
        </label>
        {#if !e2e.unlocked && !e2e.settings?.mail}
          <p class="muted small">{t("Unlock your key first. Mail is encrypted to it for good, so it has to be one that you can open.")}</p>
        {/if}
        <p class="muted small">{t("Mail already stored is encrypted too, in the background. Search then finds senders and dates, not text.")}</p>
      {/if}
      {#if policy && (policy.mail !== "forbidden" || policy.vaults !== "forbidden" || policy.collections !== "forbidden")}
        <details>
          <summary class="small">{t("Replace my key")}</summary>
          <p class="muted small">{t("If you lost every way to unlock it, or if it is not yours: somebody who was logged in as you may have put one of their own in its place.")}</p>
          {@render makeForm()}
        </details>
      {/if}
    {/if}
    {#if outcome === "done"}<p class="notice" role="status">{t("Done. Your new recovery code opens your keys; the old one opens nothing any more.")}</p>{/if}
    {#if outcome === "worthless"}<p class="notice">{t("Nothing was changed. The code just shown opens nothing: throw it away, and keep the old one.")}</p>{/if}
    <Failure error={error ?? settingsLoad.error} />
  </section>
{/if}
