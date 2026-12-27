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
  import { sure } from "../ui/sure.svelte.js";
  import { askForFactor, relogin } from "./account.js";
  import Unlock from "../e2e/Unlock.svelte";
  import { addPasskey, closed, current, e2e, exportSecret, importRecovered, lock, refresh, removeCopy, setMail, setup } from "../e2e/e2e.svelte.js";

  const jmap = useJmap();
  const hasMail = Boolean(jmap.session.primaryAccounts[MAIL]);
  const settingsLoad = loaded(() => refresh(jmap));
  let kind = $state<"pqc" | "compatible">("pqc");
  let code = $state<string | undefined>();
  let busy = $state(false);
  let error = $state<unknown>();
  let exported = $state<string | undefined>();

  async function run(action: () => Promise<unknown>): Promise<void> {
    busy = true;
    error = undefined;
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

  /** The key names every address the account sends from. */
  async function makeKey(): Promise<void> {
    // Only the first key takes no recent login. Before the question, and before a key is made for nothing.
    if (e2e.keys.length > 0 && !(await factorLogin("#/account"))) return;
    if (key && !(await sure(t("Replace your key? Others encrypt to the new one from then on."), t("Replace my key"), { details: replacing() }))) return;
    // Without mail – calendars or files alone – it is named after the login.
    const own = jmap.session.primaryAccounts[MAIL];
    const addresses = own ? (await identities(jmap, own)).map((identity) => identity.email) : [];
    if (addresses.length === 0) addresses.push(jmap.session.username);
    code = await setup(jmap, kind, [...new Set(addresses)]);
  }

  /** What a new key in place of the one in use means for what was encrypted until now. */
  function replacing(): string[] {
    return [
      e2e.unlocked
        ? t("What is encrypted to your key now stays readable to you: your new recovery code opens the earlier key, too.")
        : t("Your key is not unlocked here. What is encrypted to it can be read afterwards only with its own recovery code or a passkey for it; without them it is lost to you. If you can, cancel and unlock it first."),
      t("Passkeys that unlock your key now do not unlock the new one: add them again."),
      t("The old recovery code does not open the new key."),
    ];
  }

  const key = $derived(current());
  const policy = $derived(e2e.settings?.policy);
  const passkeyCopies = $derived(Object.keys(key?.copies ?? {}).filter((label) => label.startsWith("passkey:")));
</script>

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
      <button type="button" class={key ? "" : "primary"} disabled={busy} onclick={() => void run(makeKey)}><Icon icon={KeyRound} size={17} />{key ? t("Replace my key") : t("Make my key")}</button>
    </div>
  </div>
{/snippet}

{#snippet earlier()}
  {#if closed().length > 0}
    <p class="muted small">{t("You had another key before. Its recovery code opens it here, so that you can read what was encrypted to it.")}</p>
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
    {#if code}
      <div class="notice stack">
        <strong>{t("Your recovery code")}</strong>
        <code class="secret">{code}</code>
        <span>{t("Keep it somewhere safe. It is shown only now, and it is the only way back if you lose every passkey.")}</span>
        <button type="button" onclick={() => (code = undefined)}>{t("I have kept it")}</button>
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
                if (file) void run(async () => (code = await importRecovered(jmap, new Uint8Array(await file.arrayBuffer()))));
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
        <p class="muted small">{counted(passkeyCopies.length, "One passkey unlocks the key.", "{count} passkeys unlock the key.")}</p>
        <ul class="plain">
          {#each passkeyCopies as label (label)}
            <li class="row"><span class="muted small">{label.slice(8, 20)}…</span><button type="button" class="quiet small" onclick={() => void run(() => removeCopy(jmap, label))}>{t("Remove")}</button></li>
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
            disabled={busy || (policy.mail === "required" && e2e.settings?.mail)}
            onchange={(event) => void run(() => setMail(jmap, event.currentTarget.checked))}
          />
          <span><Icon icon={ShieldCheck} size={16} /> {t("Encrypt my mail as it arrives")}</span>
        </label>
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
    <Failure error={error ?? settingsLoad.error} />
  </section>
{/if}
