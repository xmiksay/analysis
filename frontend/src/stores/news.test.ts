import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { mockApi } from "@/test/helpers";
import { newsSummary, newsView } from "@/test/content";
import { useNewsStore } from "./news";

const ids = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => `n${from + i}`);
const page = (list: string[], total: number) => ({ body: { items: list.map((id) => newsSummary(id)), total } });
const triaged = (id: string) => ({ body: { ...newsView(id, { status: "triaged" }), warnings: [] } });

describe("news store", () => {
  beforeEach(() => setActivePinia(createPinia()));
  afterEach(() => vi.unstubAllGlobals());

  it("pages on after the rows still in the filter once a triage took some out", async () => {
    const fn = mockApi({
      "GET /api/news?status=new&offset=0&limit=50": page(ids(1, 50), 120),
      "GET /api/news?status=new&offset=47&limit=50": page(ids(51, 100), 117),
      "PUT /api/news/n1/topics": triaged("n1"),
      "PUT /api/news/n2/topics": triaged("n2"),
      "PUT /api/news/n3/topics": triaged("n3"),
    });
    const store = useNewsStore();
    await store.load({ status: "new" });
    for (const id of ["n1", "n2", "n3"]) await store.triage(id, { status: "triaged" });
    expect(store.outOfFilter.size).toBe(3);
    // The total stays the server's answer until the next page.
    expect(store.total).toBe(120);
    expect(store.hasMore).toBe(true);

    await store.more();
    // 117 left on the server: 47 of them shown, so the next page starts at 47 and n51 is not skipped.
    expect(fn.mock.calls.map(([url]) => url)).toContain("/api/news?status=new&offset=47&limit=50");
    expect(store.items.map((n) => n.id)).toEqual(ids(1, 100));
    expect(store.hasMore).toBe(true);
  });

  it("offers no more once a triage took a row out of a fully loaded list", async () => {
    mockApi({
      "GET /api/news?status=new&offset=0&limit=50": page(ids(1, 2), 2),
      "PUT /api/news/n1/topics": triaged("n1"),
    });
    const store = useNewsStore();
    await store.load({ status: "new" });
    await store.triage("n1", { status: "triaged" });
    expect([store.total, store.hasMore]).toEqual([2, false]);
  });

  it("counts a row back in the filter again", async () => {
    const fn = mockApi({
      "GET /api/news?status=new&offset=0&limit=50": page(ids(1, 50), 120),
      "GET /api/news?status=new&offset=50&limit=50": page(ids(51, 100), 120),
      "PUT /api/news/n1/topics": (body) => ({ body: { ...newsView("n1", body as object), warnings: [] } }),
    });
    const store = useNewsStore();
    await store.load({ status: "new" });
    await store.triage("n1", { status: "triaged" });
    await store.triage("n1", { status: "new" });
    expect(store.outOfFilter.size).toBe(0);
    await store.more();
    expect(fn.mock.calls.map(([url]) => url)).toContain("/api/news?status=new&offset=50&limit=50");
  });
});
