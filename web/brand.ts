// SPDX-License-Identifier: AGPL-3.0-or-later
// Whose pages these are: kernoid's, or those of the program it is built into. Then the server puts the program's name into
// the page (crates/kernoid-server/src/brand.rs: `<meta name="kernoid-brand" content="…" data-logo>`), and a style sheet
// with its accent colour, which also shows the logo of the theme.

export interface Brand {
  name: string;
  /** Whether it has a logo; else its name stands there. */
  logo: boolean;
}

export const LOGO_ON_LIGHT = "/login/brand/logo-on-light";
export const LOGO_ON_DARK = "/login/brand/logo-on-dark";

function read(): Brand | undefined {
  // The tests of plain functions have no page.
  if (typeof document === "undefined") return undefined;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="kernoid-brand"]');
  return meta?.content ? { name: meta.content, logo: meta.hasAttribute("data-logo") } : undefined;
}

/** The program's brand; none on kernoid's own pages. */
export const brand: Brand | undefined = read();

/** What the texts call the product, as `{product}`. */
export const product: string = brand?.name ?? "kernoid";
