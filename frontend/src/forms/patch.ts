/** A merge-write body (docs/api/domain.md → Merge writes): omitted = kept, `null` = cleared, `[]` = emptied. */
export type Patch<T> = { [K in keyof T]?: T[K] | null };

const blank = (v: unknown) => v === undefined || v === null || (typeof v === "string" && v.trim() === "");

/** Structural equality of JSON-like values (strings, numbers, booleans, null, arrays, plain objects). */
export function sameValue(a: unknown, b: unknown): boolean {
  if (blank(a) && blank(b)) return true;
  if (Array.isArray(a) || Array.isArray(b)) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((x, i) => sameValue(x, b[i]));
  }
  if (a && b && typeof a === "object" && typeof b === "object") {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    return [...keys].every((k) => sameValue((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
  }
  return a === b;
}

/**
 * The body of a merge write from a form: `original` is the stored record in the input's shape (`null` when
 * creating), `edited` the form's values in the same shape.
 *
 * - Updating: only the changed fields; a field cleared to blank text sends `null` (cleared / reset to its default;
 *   a required one answers `422 required` on that field); a list sends as a whole (`[]` empties it).
 * - Creating: every field with a value; blank text and empty lists are left out (the defaults).
 */
export function buildPatch<T extends object>(original: T | null, edited: T): Patch<T> {
  const out: Patch<T> = {};
  for (const key of Object.keys(edited) as (keyof T)[]) {
    const value = edited[key];
    if (original === null) {
      if (!blank(value) && !(Array.isArray(value) && value.length === 0)) out[key] = value;
    } else if (!sameValue(original[key], value)) {
      out[key] = blank(value) ? null : value;
    }
  }
  return out;
}

/** An update that changes nothing: no request is made (a write would still bump `updated_at` / a version). */
export function isEmptyPatch(patch: object): boolean {
  return Object.keys(patch).length === 0;
}

/** Comma / newline separated words → a list (trimmed, blanks dropped). */
export function splitList(text: string): string[] {
  return text
    .split(/[,\n]/)
    .map((s) => s.trim())
    .filter(Boolean);
}
