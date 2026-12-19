import { ApiError } from "@/api/client";
import type { PointInput, PointsWritten } from "@/api/types";

/** Points per write request (docs/api/series.md → Points: 1–10 000). */
export const BATCH = 10_000;

/** One series of an import: `create` = a new series (named by its slug, no unit) is created first. */
export type ImportItem = { slug: string; create: boolean; points: PointInput[] };

/** A series' outcome: what was written before an `error` (the rest of that series was not sent). */
export type ImportResult = {
  slug: string;
  created: boolean;
  /** The create answered `409 exists` (made meanwhile): the points went into that series, never renamed. */
  existed: boolean;
  written: number;
  newPoints: number;
  /** The series' points after its last successful write (`null`: none succeeded). */
  pointCount: number | null;
  error?: unknown;
  /** The point a `422 points[i].ts|value` refused. */
  point?: PointInput;
};

export interface ImportApi {
  /** Create only (`POST /api/series`): an existing slug is `409 exists`. */
  create: (slug: string) => Promise<unknown>;
  write: (slug: string, batch: PointInput[]) => Promise<PointsWritten>;
}

export function batches<T>(items: readonly T[], size = BATCH): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size));
  return out;
}

const isExists = (e: unknown) => e instanceof ApiError && e.status === 409 && e.code === "exists";

/** The point of a batch a validation error names (`points[3].ts`). */
function refused(error: unknown, batch: readonly PointInput[]): PointInput | undefined {
  if (!(error instanceof ApiError)) return undefined;
  for (const field of Object.keys(error.fields)) {
    const m = /^points\[(\d+)\]\.(?:ts|value)$/.exec(field);
    if (m) return batch[Number(m[1])];
  }
  return undefined;
}

/**
 * Writes the series one after another, each in batches of ≤ `BATCH` points; a failure stops only its series.
 * `onProgress` gets the points sent so far (a failed batch counts as done: the bar measures the work). An aborted
 * `signal` stops before the next request (the one in flight finishes); the results then hold what was done.
 */
export async function runImport(
  items: readonly ImportItem[],
  api: ImportApi,
  onProgress: (done: number, total: number) => void = () => {},
  signal?: AbortSignal,
): Promise<ImportResult[]> {
  const total = items.reduce((n, i) => n + i.points.length, 0);
  let done = 0;
  const results: ImportResult[] = [];
  for (const item of items) {
    if (signal?.aborted) break;
    const result: ImportResult = { slug: item.slug, created: false, existed: false, written: 0, newPoints: 0, pointCount: null };
    results.push(result);
    const start = done;
    try {
      if (item.create) {
        try {
          await api.create(item.slug);
          result.created = true;
        } catch (e) {
          if (!isExists(e)) throw e;
          result.existed = true;
        }
      }
      for (const batch of batches(item.points)) {
        if (signal?.aborted) break;
        try {
          const w = await api.write(item.slug, batch);
          result.written += w.written;
          result.newPoints += w.created;
          result.pointCount = w.point_count;
        } catch (e) {
          const point = refused(e, batch);
          if (point) result.point = point;
          throw e;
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
