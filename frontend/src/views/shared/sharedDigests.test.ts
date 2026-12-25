import { afterEach, describe, expect, it, vi } from "vitest";
import type { SharedDigest, SharedTopics } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { snapshotRow } from "@/test/content";

const RUN = "2026-12-24T12:00:00Z";
const PUB = { slug: "pub", name: "Pub Lab" };
const TREE: SharedTopics = { space: PUB, items: [{ slug: "energy", parent: null, title: "Energy", position: 0 }] };
const base = { "GET /api/shared/pub/topics": { body: TREE } };
const enc = encodeURIComponent;

const DIGEST: SharedDigest = {
  space: PUB,
  run: RUN,
  title: "Morning run",
  summary: "Calm",
  body: "See [old](/@pub/analyses/old) and [z](/@other/analyses/z).",
  pages: [{ topic: "energy", kind: "page", page: "outlook", title: "Outlook", version_id: "v1", version_at: RUN, current: true }],
  analyses: [{ slug: "old", title: "Old take", status: "active" }],
  markets: { as_of: RUN, rows: [snapshotRow("gas", { topics: [{ slug: "energy", title: "Energy" }] })], total: 1, truncated: false },
  cross_links: [{ path: "/@other/analyses/z", space: "other", kind: "analysis", key: "z", available: false }],
  created_at: RUN,
  updated_at: RUN,
};

describe("a followed space's digests", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists them by day with reader links, from the space's nav", async () => {
    const fn = mockApi({
      ...base,
      "GET /api/shared/pub/digests?limit=50": {
        body: { items: [{ run: RUN, title: "Morning run", summary: "Calm", cross_links: [], updated_at: RUN }], total: 1 },
      },
    });
    const { wrapper } = await mountApp("/@pub/digests", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/shared/pub/digests?limit=50");
    expect(wrapper.findAll("[data-test=shared-nav] a").map((a) => a.attributes("href"))).toContain("/@pub/digests");
    expect(wrapper.find(`[data-test="digest-${RUN}"] [data-test=title]`).attributes("href")).toBe(`/@pub/digests/${RUN}`);
  });

  it("shows one read-only: reader links, a plain frozen table, no delete", async () => {
    mockApi({ ...base, [`GET /api/shared/pub/digests/${enc(RUN)}`]: { body: DIGEST } });
    const { wrapper } = await mountApp(`/@pub/digests/${RUN}`, spaceCtx("owner"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Morning run");
    expect(wrapper.find("[data-test=body] a").attributes("href")).toBe("/@pub/analyses/old");
    expect(wrapper.find("[data-test=body] [data-test=unavailable]").text()).toMatch(/^z/);
    expect(wrapper.find("[data-test=page-energy-outlook] a").attributes("href")).toBe("/@pub/topics/energy/overview/outlook");
    expect(wrapper.find("[data-test=analysis-old] a").attributes("href")).toBe("/@pub/analyses/old");
    expect(wrapper.find("[data-test=row-gas] a").exists()).toBe(false);
    expect(wrapper.find("[data-test=row-gas] [data-test=name]").text()).toBe("Series gas");
    expect(wrapper.find("[data-test=digest-series]").exists()).toBe(false);
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
  });

  it("says a digest that is not shared is not available", async () => {
    mockApi({ ...base, [`GET /api/shared/pub/digests/${enc(RUN)}`]: { status: 404, body: { code: "not_found" } } });
    const { wrapper } = await mountApp(`/@pub/digests/${RUN}`, spaceCtx("viewer"));
    expect(wrapper.find("[data-test=unavailable]").text()).toContain("not shared");
  });
});
