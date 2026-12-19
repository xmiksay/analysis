import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { effectScope } from "vue";
import { useNow } from "./useNow";

describe("useNow", () => {
  beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 11, 19, 23, 59, 30) }));
  afterEach(() => vi.useRealTimers());

  it("follows the clock every minute while used, and stops when the last user goes", () => {
    const a = effectScope();
    const b = effectScope();
    const now = a.run(() => useNow())!;
    b.run(() => useNow());
    const start = now.value;
    expect(start).toBe(new Date(2026, 11, 19, 23, 59, 30).getTime());
    vi.advanceTimersByTime(60_000);
    expect(now.value).toBe(start + 60_000);
    a.stop();
    vi.advanceTimersByTime(60_000);
    expect(now.value).toBe(start + 120_000);
    b.stop();
    vi.advanceTimersByTime(60_000);
    expect(now.value).toBe(start + 120_000);
    expect(vi.getTimerCount()).toBe(0);
  });
});
