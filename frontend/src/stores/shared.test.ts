import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { mockApi, type Reply } from "@/test/helpers";
import { useSharedAnalysesStore } from "./shared";

const AT = "2026-12-03T12:00:00Z";
const item = (slug: string) => ({
  slug,
  title: slug,
  summary: "",
  status: "active",
  relevance: "high",
  impact: "neutral",
  topics: [],
  updated_at: AT,
});
const page = (...slugs: string[]): Reply => ({ body: { items: slugs.map(item), total: slugs.length } });

describe("shared analyses store", () => {
  beforeEach(() => setActivePinia(createPinia()));
  afterEach(() => vi.unstubAllGlobals());

  it("clears another space's list at once, not when its answer comes", async () => {
    let release!: (r: Reply) => void;
    const held = new Promise<Reply>((resolve) => (release = resolve));
    mockApi({ "GET /api/shared/a/analyses": page("a1", "a2"), "GET /api/shared/b/analyses": () => held });
    const store = useSharedAnalysesStore();
    await store.load({ space: "a" });
    expect(store.items.map((a) => a.slug)).toEqual(["a1", "a2"]);

    const pending = store.load({ space: "b" });
    await flushPromises();
    expect(store.items).toEqual([]);
    expect(store.total).toBe(0);

    release(page("b1"));
    await pending;
    expect(store.items.map((a) => a.slug)).toEqual(["b1"]);
    expect(store.total).toBe(1);
  });

  it("keeps the list while the same space's filter changes", async () => {
    let release!: (r: Reply) => void;
    const held = new Promise<Reply>((resolve) => (release = resolve));
    mockApi({ "GET /api/shared/a/analyses": page("a1"), "GET /api/shared/a/analyses?q=x&offset=0&limit=50": () => held });
    const store = useSharedAnalysesStore();
    await store.load({ space: "a" });
    const pending = store.load({ space: "a", q: "x" });
    await flushPromises();
    expect(store.items.map((a) => a.slug)).toEqual(["a1"]);
    release(page());
    await pending;
    expect(store.items).toEqual([]);
  });
});
