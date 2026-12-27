<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The logins of an account's apps, each to end, or all at once: for the account itself and for administrators. -->
<script lang="ts">
  import type { AppLogin } from "@kernoid/sdk";

  import { access } from "./appLogins.js";
  import { t } from "./i18n.js";

  /** As the SDK or the administration's API gives it. */
  type Login = Omit<AppLogin, "user_agent"> & { user_agent?: string | null };
  type Props = {
    logins: readonly Login[];
    /** Said when there are none. */
    empty: string;
    busy: boolean;
    when: (at: string) => string;
    end: (login: Login) => void;
    endAll: () => void;
  };
  const { logins, empty, busy, when, end, endAll }: Props = $props();
  const newest = $derived([...logins].sort((a, b) => b.created_at.localeCompare(a.created_at)));
</script>

<ul class="rows">
  {#each newest as login (login.id)}
    <li>
      <span class="grow">
        {login.application_name}
        <small class="muted">
          – {login.user_agent ? t("calls itself “{name}”", { name: login.user_agent.slice(0, 60) }) : t("Unknown device")}.
          {t("Logged in {since}, last used {used}. Access: {access}", {
            since: when(login.created_at),
            used: when(login.last_used_at),
            access: access(login.scopes),
          })}
        </small>
      </span>
      <button type="button" class="quiet danger" disabled={busy} onclick={() => end(login)}>{t("Log out")}</button>
    </li>
  {:else}
    <li class="muted">{empty}</li>
  {/each}
</ul>
{#if logins.length > 1}
  <button type="button" class="quiet danger" disabled={busy} onclick={endAll}>{t("End all logins of apps")}</button>
{/if}
