import type { PointInput, PointsWritten } from "@/api/types";

/** Points per write request (docs/api/series.md → Points: 1–10 000). */
export const BATCH = 10_000;

/** One series of an import: `create` = a new series (named by its slug, no unit) is created first. */
export type ImportItem = { slug: string; create: boolean; points: PointInput[] };

/** A series' outcome: what was written before an `error` (the rest of that series was not sent). */
export type ImportResult = {
  slug: string;
  created: boolean;
  written: number;
  newPoints: number;
  /** The series' points after its last successful write (`null`: none succeeded). */
  pointCount: number | null;
  error?: unknown;
};

export interface ImportApi {
  create: (slug: string) => Promise<unknown>;
  write: (slug: string, batch: PointInput[]) => Promise<PointsWritten>;
}

export function batches<T>(items: readonly T[], size = BATCH): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size));
  return out;
}

/**
 * Writes the series one after another, each in batches of ≤ `BATCH` points; a failure stops only its series.
 * `onProgress` gets the points sent so far (a failed batch counts as done: the bar measures the work).
 */
export async function runImport(
  items: readonly ImportItem[],
  api: ImportApi,
  onProgress: (done: number, total: number) => void = () => {},
): Promise<ImportResult[]> {
  const total = items.reduce((n, i) => n + i.points.length, 0);
  let done = 0;
  const results: ImportResult[] = [];
  for (const item of items) {
    const result: ImportResult = { slug: item.slug, created: false, written: 0, newPoints: 0, pointCount: null };
    results.push(result);
    const start = done;
    try {
      if (item.create) {
        await api.create(item.slug);
        result.created = true;
      }
      for (const batch of batches(item.points)) {
        try {
          const w = await api.write(item.slug, batch);
          result.written += w.written;
          result.newPoints += w.created;
          result.pointCount = w.point_count;
        } finally {
          done += batch.length;
          onProgress(done, total);
        }
      }
    } catch (error) {
      result.error = error;
      // The batches never sent count as done too.
      done = start + item.points.length;
      onProgress(done, total);
    }
  }
  return results;
}
