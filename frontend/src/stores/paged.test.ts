import { describe, expect, it } from "vitest";
import { defineComponent, ref } from "vue";
import { flushPromises, mount } from "@vue/test-utils";
import { ApiError } from "@/api/client";
import { useAction } from "@/composables/useAction";
import { i18n } from "@/i18n";
import { beforeRun, latestOnly, pagedList, runList } from "./paged";

/** A promise settled from outside, to order answers. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type Item = { id: string };
type Q = { q?: string };
const items = (...ids: string[]): Item[] => ids.map((id) => ({ id }));

/** A pagedList whose requests wait until the test settles them. */
function controlled() {
  const requests: { query: Q & { offset: number; limit: number }; reply: ReturnType<typeof deferred<{ items: Item[]; total: number }>> }[] = [];
  const list = pagedList<Item, Q>(
    (query) => {
      const reply = deferred<{ items: Item[]; total: number }>();
      requests.push({ query, reply });
      return reply.promise;
    },
    (i) => i.id,
    2,
  );
  return { list, requests };
}

describe("latestOnly", () => {
  it("drops an older answer and an older failure", async () => {
    const latest = latestOnly();
    const applied: string[] = [];
    const older = deferred<string>();
    const newer = deferred<string>();
    const first = latest(older.promise, (v) => applied.push(v));
    const second = latest(newer.promise, (v) => applied.push(v));
    newer.resolve("new");
    older.reject(new ApiError(404, "not_found"));
    await expect(first).resolves.toBeUndefined();
    await second;
    expect(applied).toEqual(["new"]);
  });

  it("rethrows the latest call's failure", async () => {
    const latest = latestOnly();
    await expect(latest(Promise.reject(new ApiError(404, "not_found")), () => undefined)).rejects.toThrow();
  });
});

describe("pagedList", () => {
  it("lets only the latest load land, its answer or its failure", async () => {
    const { list, requests } = controlled();
    const old = list.load({ q: "a" });
    const cur = list.load({ q: "b" });
    requests[1]!.reply.resolve({ items: items("b1"), total: 1 });
    requests[0]!.reply.reject(new ApiError(500, "internal"));
    await expect(old).resolves.toBeUndefined();
    await cur;
    expect(list.items.value).toEqual(items("b1"));

    const failing = list.load({ q: "c" });
    requests[2]!.reply.reject(new ApiError(500, "internal"));
    await expect(failing).rejects.toThrow();
  });

  it("appends a page without the items already shown", async () => {
    const { list, requests } = controlled();
    const load = list.load({});
    requests[0]!.reply.resolve({ items: items("x", "y"), total: 4 });
    await load;
    const more = list.more();
    expect(requests[1]!.query).toEqual({ offset: 2, limit: 2 });
    // An item inserted ahead shifted "y" into the next page.
    requests[1]!.reply.resolve({ items: items("y", "z"), total: 5 });
    await more;
    expect(list.items.value).toEqual(items("x", "y", "z"));
  });

  it("pages from the count of the loaded items still matching, and derives hasMore from it", async () => {
    const requests: (Q & { offset: number; limit: number })[] = [];
    const replies = [
      { items: items("x", "y"), total: 3 },
      // "x" left the filter meanwhile: the server lists y, z.
      { items: items("y", "z"), total: 2 },
    ];
    const out = ref(new Set<string>());
    const list = pagedList<Item, Q>(
      (query) => {
        requests.push(query);
        return Promise.resolve(replies[requests.length - 1]!);
      },
      (i) => i.id,
      2,
      (shown) => shown.filter((i) => !out.value.has(i.id)).length,
    );
    await list.load({});
    out.value = new Set(["x"]);
    expect(list.hasMore.value).toBe(true);
    await list.more();
    expect(requests[1]).toEqual({ offset: 1, limit: 2 });
    expect(list.items.value).toEqual(items("x", "y", "z"));
    expect(list.hasMore.value).toBe(false);
  });

  it("does not page while a load is in flight", async () => {
    const { list, requests } = controlled();
    const first = list.load({ q: "a" });
    requests[0]!.reply.resolve({ items: items("a1", "a2"), total: 4 });
    await first;
    const load = list.load({ q: "b" });
    await list.more();
    expect(requests).toHaveLength(2);
    requests[1]!.reply.resolve({ items: items("b1"), total: 1 });
    await load;
    expect(list.items.value).toEqual(items("b1"));
  });
});

describe("useAction", () => {
  it("leaves busy and error to the latest run", async () => {
    let action!: ReturnType<typeof useAction>;
    mount(
      defineComponent({
        setup() {
          action = useAction();
          return () => null;
        },
      }),
      { global: { plugins: [i18n] } },
    );
    const older = deferred<void>();
    const newer = deferred<void>();
    const first = action.run(() => older.promise);
    void action.run(() => newer.promise);
    older.reject(new ApiError(500, "internal"));
    expect(await first).toBe(false);
    expect(action.error.value).toBeNull();
    expect(action.busy.value).toBe(true);
    newer.resolve();
    await flushPromises();
    expect(action.busy.value).toBe(false);
  });
});

describe("runList", () => {
  const runs = (...r: string[]) => r.map((run) => ({ run }));

  it("pages older runs by `to` = the oldest shown run minus a second", async () => {
    const queries: { to?: string; limit: number }[] = [];
    const pages = [
      { items: runs("2026-12-25T06:00:00Z", "2026-12-24T06:00:00Z"), total: 3 },
      { items: runs("2026-12-23T06:00:00Z"), total: 1 },
    ];
    const list = runList((q) => {
      queries.push(q);
      return Promise.resolve(pages[queries.length - 1]!);
    }, 2);
    await list.load();
    expect(list.total.value).toBe(3);
    expect(list.hasMore.value).toBe(true);
    await list.more();
    expect(queries).toEqual([{ limit: 2 }, { to: "2026-12-24T05:59:59Z", limit: 2 }]);
    expect(list.items.value.map((i) => i.run)).toEqual(["2026-12-25T06:00:00Z", "2026-12-24T06:00:00Z", "2026-12-23T06:00:00Z"]);
    expect(list.total.value).toBe(3);
    expect(list.hasMore.value).toBe(false);
  });

  it("does not page while a load is in flight", async () => {
    const reply = deferred<{ items: { run: string }[]; total: number }>();
    let n = 0;
    const list = runList(() => {
      n++;
      return reply.promise;
    });
    const loading = list.load();
    await list.more();
    reply.resolve({ items: [], total: 0 });
    await loading;
    expect(n).toBe(1);
  });

  it("computes the previous second across a day", () => {
    expect(beforeRun("2027-01-01T00:00:00Z")).toBe("2026-12-31T23:59:59Z");
  });
});
