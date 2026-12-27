// SPDX-License-Identifier: AGPL-3.0-or-later
// What a program says about itself – the scopes it made up, its name for itself – on pages where a person decides
// something. It is shown apart from kernoid's own sentences, short and without characters that hide or turn text.

/** At most `most` characters of printable ASCII, which is all such a name is made of; others leave a mark. */
export function excerpt(text: string, most = 40): string {
  const marked = text.replace(/[^\x21-\x7e]+/gu, "\ufffd");
  return marked.length > most ? `${marked.slice(0, most)}…` : marked;
}

/** The scopes kernoid knows; the pages have words for them. */
const KNOWN = ["openid", "profile", "email", "offline_access", "mail", "urn:kernoid:data", "urn:kernoid:data:tasks", "urn:kernoid:project:roles"];

/** The others: the first three, each `quoted` as the language does it, and how many more there are. */
export function unknownScopes(scopes: readonly string[], quoted: (name: string) => string): { names: string; more: number } | undefined {
  const others = scopes.filter((scope) => !KNOWN.includes(scope) && !scope.startsWith("urn:kernoid:tenant:"));
  if (others.length === 0) return undefined;
  const names = others.slice(0, 3).map((scope) => quoted(excerpt(scope)));
  return { names: names.join(", "), more: Math.max(0, others.length - 3) };
}
