<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- New recovery codes, shown once. -->
<script lang="ts">
  import { t } from "../i18n.js";
  import Action from "../ui/Action.svelte";
  import Card from "../ui/Card.svelte";

  let { codes, done }: { codes: string[]; done: () => Promise<void> } = $props();
  /** Closing the page before they are saved is asked about: the earlier ones no longer work. */
  let saved = false;
</script>

<svelte:window onbeforeunload={(event) => !saved && event.preventDefault()} />
<Card title={t("Recovery codes")}>
  <p>{t("If you lose your devices, each of these codes lets you log in once. Keep them somewhere safe – they are shown only now.")}</p>
  <ol class="codes">
    {#each codes as code (code)}
      <li>{code}</li>
    {/each}
  </ol>
  <Action label={t("I have saved them")} run={async () => {
    saved = true;
    await done();
  }} kind="primary" />
</Card>
