import { ApiError } from "@/api/client";

/** A slug suggestion from a title: ASCII, lowercase, `[a-z0-9-]`, at most `max` characters. */
export function slugify(title: string, max = 80): string {
  return title
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, max)
    .replace(/^-+|-+$/g, "");
}

/** Whether a `GET` of the record finds it (a 404 = free; any other failure propagates). */
export async function found(fetch: () => Promise<unknown>): Promise<boolean> {
  try {
    await fetch();
    return true;
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return false;
    throw e;
  }
}

/**
 * Before a create: an upsert by an existing slug would silently merge into that record, so a taken slug is a
 * field error (`taken`) here, as is a missing one (it is the path of the write).
 */
export async function assertNewSlug(slug: string, exists: (slug: string) => boolean | Promise<boolean>): Promise<void> {
  if (!slug) throw new ApiError(422, "validation", { slug: "required" });
  if (await exists(slug)) throw new ApiError(422, "validation", { slug: "taken" });
}
