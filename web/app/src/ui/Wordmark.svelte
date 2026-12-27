<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Whose app this is: the logo, or else the name, of the program kernoid is built into; without one, kernoid's wordmark
     as given. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { brand, LOGO_ON_DARK, LOGO_ON_LIGHT } from "../../../brand.js";

  let { children }: { children: Snippet } = $props();
</script>

{#if brand?.logo}
  <img src={LOGO_ON_LIGHT} alt={brand.name} class="brand-logo brand-on-light" />
  <img src={LOGO_ON_DARK} alt={brand.name} class="brand-logo brand-on-dark" />
{:else if brand}
  {brand.name}
{:else}
  {@render children()}
{/if}
