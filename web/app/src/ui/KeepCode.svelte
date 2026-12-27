<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A code that is shown once. It has the page to itself, and goes only once the person says that they have kept it, or
     that they do not want it: also with Escape, a click beside it, the browser's Back or closing the page. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import Dialog from "../admin/ui/Dialog.svelte";
  import { t } from "../i18n.js";
  import { guardLeaving } from "./leaving.js";
  import { sure } from "./sure.svelte.js";

  let {
    title,
    action,
    leave,
    cancel = t("Cancel"),
    onkept,
    onleave,
    children,
  }: {
    title: string;
    /** What the button does, once the code is kept. */
    action: string;
    /** The question before it goes without that, and its button. */
    leave: [question: string, action: string];
    cancel?: string;
    onkept: () => void;
    onleave: () => void;
    children: Snippet;
  } = $props();

  let kept = $state(false);

  async function close(target?: string): Promise<void> {
    if (!(await sure(leave[0], leave[1]))) return;
    onleave();
    if (target !== undefined) window.location.hash = target;
  }
  $effect(() =>
    guardLeaving((target) => {
      void close(target);
      return true;
    }),
  );
</script>

<svelte:window onbeforeunload={(event) => event.preventDefault()} />
<Dialog {title} onClose={() => void close()}>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      if (kept) onkept();
    }}
  >
    {@render children()}
    <label class="inline"><input type="checkbox" bind:checked={kept} /><span>{t("I have kept it somewhere safe")}</span></label>
    <div class="actions end">
      <button type="button" onclick={() => void close()}>{cancel}</button>
      <button type="submit" class="primary" disabled={!kept}>{action}</button>
    </div>
  </form>
</Dialog>
