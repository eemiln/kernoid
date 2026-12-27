// SPDX-License-Identifier: AGPL-3.0-or-later
// Going to another page of the app – the browser's Back, a link – while something on this one would be lost by it.
// The listeners of the window are called in the order in which they were added, whether they capture or not, and a page that
// follows the address is gone before a listener of its own is asked. So there is one listener, added when this file is
// loaded: Shell.svelte imports it, and adds its own after that.

const guards: ((target: string) => boolean)[] = [];

window.addEventListener("hashchange", (event) => {
  if (!guards.at(-1)?.(window.location.hash)) return;
  event.stopImmediatePropagation();
  history.pushState(null, "", new URL(event.oldURL).hash || "#/");
});

/** For as long as it is not undone, `stay` says whether the page stays when the address becomes `target`; it asks the
 * person, and goes there itself after a yes. Of several the last one is asked. */
export function guardLeaving(stay: (target: string) => boolean): () => void {
  guards.push(stay);
  return () => void guards.splice(guards.indexOf(stay), 1);
}
