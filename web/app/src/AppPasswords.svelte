<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- An account's app passwords, each to remove, or all at once: for the account itself and for administrators. -->
<script lang="ts">
  import { t } from "./i18n.js";

  type Entry = { id: string; name: string; created_at: string; last_used_at?: string | null };
  type Props = {
    entries: readonly Entry[];
    /** Said when there are none. */
    empty: string;
    busy: boolean;
    when: (at: string) => string;
    remove: (entry: Entry) => void;
    removeAll: () => void;
  };
  const { entries, empty, busy, when, remove, removeAll }: Props = $props();
</script>

<ul class="rows">
  {#each entries as entry (entry.id)}
    <li>
      <span class="grow">
        {entry.name}
        <small class="muted">
          – {t("made {made}, last used {used}", { made: when(entry.created_at), used: entry.last_used_at ? when(entry.last_used_at) : t("never") })}
        </small>
      </span>
      <button type="button" class="quiet danger" disabled={busy} onclick={() => remove(entry)}>{t("Remove")}</button>
    </li>
  {:else}
    <li class="muted">{empty}</li>
  {/each}
</ul>
{#if entries.length > 1}
  <button type="button" class="quiet danger" disabled={busy} onclick={removeAll}>{t("Remove all app passwords")}</button>
{/if}
