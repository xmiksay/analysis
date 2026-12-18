/** `done`: the item was written; `unchanged`: nothing to write for it (no request made). */
export type BulkOutcome = "done" | "unchanged";
export type BulkFailure<T> = { item: T; error: unknown };
export type BulkSummary<T> = { done: number; unchanged: number; failed: BulkFailure<T>[] };

/**
 * Runs `task` once per item, at most `concurrency` at a time (one request per item, no server-side batch).
 * A failed item does not stop the others; `onProgress` gets the number finished so far. Failures are
 * returned in the items' order.
 */
export async function runBulk<T>(
  items: readonly T[],
  task: (item: T) => Promise<BulkOutcome>,
  { concurrency = 4, onProgress }: { concurrency?: number; onProgress?: (finished: number) => void } = {},
): Promise<BulkSummary<T>> {
  const summary: BulkSummary<T> = { done: 0, unchanged: 0, failed: [] };
  const failedAt: number[] = [];
  let next = 0;
  let finished = 0;

  async function worker(): Promise<void> {
    while (next < items.length) {
      const index = next++;
      const item = items[index]!;
      try {
        summary[await task(item)]++;
      } catch (error) {
        summary.failed.push({ item, error });
        failedAt.push(index);
      }
      onProgress?.(++finished);
    }
  }

  await Promise.all(Array.from({ length: Math.max(1, Math.min(concurrency, items.length)) }, worker));
  const order = failedAt.map((at, i) => [at, summary.failed[i]!] as const).sort(([a], [b]) => a - b);
  summary.failed = order.map(([, f]) => f);
  return summary;
}
