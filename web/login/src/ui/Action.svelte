<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A button that runs an action, showing its error next to it; with `wait`, only once it has been seen for a moment. -->
<script lang="ts">
  import { describe } from "../describe.js";
  import Message from "./Message.svelte";

  let { label, run, kind = "secondary", wait = false }: { label: string; run: () => Promise<void>; kind?: string; wait?: boolean } = $props();

  /** How long a button that waits is there before it takes a click, in milliseconds. */
  const MOMENT = 700;

  let seen = $state(false);
  let busy = $state(false);
  let error = $state<string>();

  // Anew whenever the page comes to the front: the time in the background does not count.
  $effect(() => {
    if (!wait) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const start = () => {
      clearTimeout(timer);
      seen = false;
      if (document.visibilityState === "visible") timer = setTimeout(() => (seen = true), MOMENT);
    };
    start();
    document.addEventListener("visibilitychange", start);
    window.addEventListener("focus", start);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", start);
      window.removeEventListener("focus", start);
    };
  });

  function click(): void {
    busy = true;
    error = undefined;
    run()
      .catch((failure: unknown) => (error = describe(failure)))
      .finally(() => (busy = false));
  }
</script>

<div class="action">
  <button type="button" class={kind} disabled={busy || (wait && !seen)} onclick={click}>{label}</button>
  <span class="status">
    {#if error}
      <Message text={error} />
    {/if}
  </span>
</div>
