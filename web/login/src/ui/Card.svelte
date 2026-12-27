<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The page frame: wordmark – kernoid's, or the brand of the program it is built into –, heading, content, and
     below it the licences of what others made. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { t } from "../i18n.js";
  import { brand, LOGO_ON_DARK, LOGO_ON_LIGHT } from "../../../brand.js";

  let { title, children }: { title: string; children?: Snippet } = $props();

  /** Whether the page is light: as the web app chose (theme.ts), else as the system is. */
  function lightTheme(): boolean {
    const chosen = document.documentElement.getAttribute("data-theme");
    return chosen ? chosen === "light" : window.matchMedia("(prefers-color-scheme: light)").matches;
  }
</script>

<section class="card">
  {#if brand?.logo}
    <div class="wordmark">
      <img src={LOGO_ON_LIGHT} alt={brand.name} class="brand-logo brand-on-light" />
      <img src={LOGO_ON_DARK} alt={brand.name} class="brand-logo brand-on-dark" />
    </div>
  {:else if brand}
    <p class="wordmark own">{brand.name}</p>
  {:else}
    <img src={`/login/kernoid-wordmark-flat-on-${lightTheme() ? "light" : "dark"}.svg`} alt="kernoid" class="wordmark" width="140" />
  {/if}
  <h1 tabindex="-1">{title}</h1>
  {@render children?.()}
</section>
<p class="licenses"><a href="/login/licenses.txt" target="_blank" rel="noopener">{t("Licences")}</a></p>
