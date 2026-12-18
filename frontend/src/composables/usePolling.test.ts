import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { effectScope } from "vue";
import { usePolling } from "./usePolling";

function poll(tick: () => Promise<boolean>) {
  const scope = effectScope();
  const p = scope.run(() => usePolling(tick))!;
  return { ...p, scope };
}

describe("usePolling", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("ticks every 3 s until the tick says stop", async () => {
    let n = 0;
    const tick = vi.fn(() => Promise.resolve(++n < 3));
    const p = poll(tick);
    p.start();
    await vi.advanceTimersByTimeAsync(2999);
    expect(tick).toHaveBeenCalledTimes(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(tick).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(tick).toHaveBeenCalledTimes(3);
    expect(p.active.value).toBe(false);
    expect(p.timedOut.value).toBe(false);
  });

  it("gives up after 2 minutes", async () => {
    const tick = vi.fn(() => Promise.resolve(true));
    const p = poll(tick);
    p.start();
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(tick).toHaveBeenCalledTimes(40);
    expect(p.active.value).toBe(false);
    expect(p.timedOut.value).toBe(true);
    p.start();
    expect(p.timedOut.value).toBe(false);
    expect(p.active.value).toBe(true);
  });

  it("keeps going after a failed tick", async () => {
    let n = 0;
    const tick = vi.fn(() => (++n === 1 ? Promise.reject(new Error("x")) : Promise.resolve(false)));
    const p = poll(tick);
    p.start();
    await vi.advanceTimersByTimeAsync(6000);
    expect(tick).toHaveBeenCalledTimes(2);
    expect(p.active.value).toBe(false);
  });

  it("stops when its scope is disposed, also with a tick in flight", async () => {
    let resolve: (v: boolean) => void = () => undefined;
    const tick = vi.fn(() => new Promise<boolean>((r) => (resolve = r)));
    const p = poll(tick);
    p.start();
    await vi.advanceTimersByTimeAsync(3000);
    p.scope.stop();
    resolve(true);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(tick).toHaveBeenCalledTimes(1);
    expect(p.active.value).toBe(false);
  });
});
