import type { LocationQuery } from "vue-router";

/** The non-empty string values of `keys` in a route query (repeated keys: the first). */
export function readQuery<K extends string>(query: LocationQuery, keys: readonly K[]): Partial<Record<K, string>> {
  const out: Partial<Record<K, string>> = {};
  for (const key of keys) {
    const raw = query[key];
    const value = Array.isArray(raw) ? raw[0] : raw;
    if (typeof value === "string" && value.trim() !== "") out[key] = value.trim();
  }
  return out;
}

/** A route query of the non-empty values, so a cleared filter leaves the URL. */
export function writeQuery(values: Partial<Record<string, string>>): Record<string, string> {
  return Object.fromEntries(Object.entries(values).filter((e): e is [string, string] => !!e[1]?.trim()));
}
