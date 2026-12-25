import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { confirmIn } from "@/test/forms";
import { calls, mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { digestSummary, digestView, page, series, snapshotRow } from "@/test/content";

// R1 and R2 half an hour apart around noon UTC: one local day in every time zone.
const R1 = "2026-12-24T12:30:00Z";
const R2 = "2026-12-24T12:00:00Z";
const R3 = "2026-12-20T12:00:00Z";
const enc = (run: string) => encodeURIComponent(run);

describe("digests timeline", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("groups the runs by day, newest first, and pages older ones by their run", async () => {
    const fn = mockApi({
      "GET /api/digests?limit=50": { body: { items: [digestSummary(R1, { summary: "All **calm**" }), digestSummary(R2)], total: 3 } },
      [`GET /api/digests?to=${enc("2026-12-24T11:59:59Z")}&limit=50`]: { body: page([digestSummary(R3)]) },
    });
    const { wrapper } = await mountApp("/digests", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 3");
    expect(wrapper.findAll("[data-test=timeline] > li").map((d) => d.findAll("[data-test=title]").length)).toEqual([2]);
    const first = wrapper.find(`[data-test="digest-${R1}"]`);
    expect(first.find("[data-test=title]").attributes("href")).toBe(`/digests/${R1}`);
    expect(first.find("[data-test=time]").attributes("datetime")).toBe(R1);
    expect(first.find("[data-test=summary] strong").text()).toBe("calm");

    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain(`GET /api/digests?to=${enc("2026-12-24T11:59:59Z")}&limit=50`);
    expect(wrapper.findAll("[data-test=timeline] > li").map((d) => d.findAll("[data-test=title]").length)).toEqual([2, 1]);
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);
  });

  it("says when there is none", async () => {
    mockApi({ "GET /api/digests?limit=50": { body: page([]) } });
    const { wrapper } = await mountApp("/digests", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=none]").text()).toBe("No digests yet.");
  });
});

describe("digest detail", () => {
  afterEach(() => vi.unstubAllGlobals());

  const detail = () =>
    digestView(R1, {
      title: "Morning run",
      body: "See [the other](/digests/2026-12-20T12:00:00Z).",
      pages: [
        { topic: "t", kind: "page", page: "p", title: "Outlook", version_id: "v1", version_at: R1, current: true },
        { topic: "t", kind: "review", page: null, title: "T", version_id: "v2", version_at: R1, current: false },
        { topic: "t", kind: "page", page: "old", title: "Old", version_id: "v3", version_at: null, current: false },
        { topic: "x", kind: "page", page: "gone", title: null, version_id: "v4", version_at: null, current: false },
      ],
      analyses: [
        { slug: "a", title: "Chips", status: "superseded" },
        { slug: "lost", title: null, status: null },
      ],
      series: [
        { slug: "cnb", name: "CNB rate" },
        { slug: "old", name: null },
      ],
      markets: { as_of: R1, rows: [snapshotRow("cnb", { polarity: "up_bad", change_1d: 0.25 })], total: 1, truncated: false },
      backlinks: [{ kind: "analysis", key: "a", title: "Chips" }],
      backlinks_total: 1,
    });

  it("shows the body, the frozen markets table and the links as they stand now", async () => {
    mockApi({ [`GET /api/digests/${enc(R1)}`]: { body: detail() } });
    const { wrapper } = await mountApp(`/digests/${R1}`, spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Morning run");
    expect(wrapper.find("[data-test=run]").attributes("datetime")).toBe(R1);
    expect(wrapper.find("[data-test=as-of]").text()).toMatch(/^as of /);
    const change = wrapper.find("[data-test=digest-markets] [data-test=row-cnb] [data-test=d1] [data-test=change]");
    expect(change.attributes("data-tone")).toBe("bad");
    expect(wrapper.find("[data-test=row-cnb] [data-test=name]").attributes("href")).toBe("/series/cnb");

    const pageRow = (id: string) => wrapper.find(`[data-test=page-${id}]`);
    expect(pageRow("t-p").find("a").attributes("href")).toBe("/topics/t/overview/p");
    expect(pageRow("t-p").find("[data-test=state]").exists()).toBe(false);
    expect(pageRow("t-review").find("a").attributes("href")).toBe("/topics/t/review");
    expect(pageRow("t-review").find("[data-test=state]").text()).toBe("updated since");
    expect(pageRow("t-old").find("[data-test=state]").text()).toBe("version no longer kept");
    expect(pageRow("x-gone").find("a").exists()).toBe(false);
    expect(pageRow("x-gone").find("[data-test=gone]").text()).toBe("x / gone");

    expect(wrapper.find("[data-test=analysis-a] a").attributes("href")).toBe("/analyses/a");
    expect(wrapper.find("[data-test=analysis-a] [data-test=status]").text()).toBe("superseded");
    expect(wrapper.find("[data-test=analysis-lost] a").exists()).toBe(false);
    expect(wrapper.find("[data-test=series-cnb] a").attributes("href")).toBe("/series/cnb");
    expect(wrapper.find("[data-test=series-old]").text()).toContain("unavailable");
    expect(wrapper.find("[data-test=backlinks] a").attributes("href")).toBe("/analyses/a");
    expect(wrapper.find("[data-test=delete]").exists()).toBe(false);
  });

  it("follows a digest link of the body in the SPA", async () => {
    mockApi({
      [`GET /api/digests/${enc(R1)}`]: { body: detail() },
      [`GET /api/digests/${enc(R3)}`]: { body: digestView(R3, { title: "Older run" }) },
    });
    const { wrapper, router } = await mountApp(`/digests/${R1}`, spaceCtx("viewer"));
    await wrapper.find("[data-test=body] a").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.name).toBe("digest");
    expect(wrapper.find("[data-test=heading]").text()).toBe("Older run");
  });

  it("lets an editor delete it after confirming, then opens the timeline", async () => {
    const fn = mockApi({
      [`GET /api/digests/${enc(R1)}`]: { body: detail() },
      [`DELETE /api/digests/${enc(R1)}`]: { status: 204 },
      "GET /api/digests?limit=50": { body: page([]) },
    });
    const { wrapper, router } = await mountApp(`/digests/${R1}`, spaceCtx("editor"));
    await wrapper.find("[data-test=delete] [data-test=confirm-open]").trigger("click");
    expect(wrapper.find("[data-test=confirm-message]").text()).toBe("Delete the digest Morning run?");
    await wrapper.find("[data-test=delete] [data-test=confirm-no]").trigger("click");
    expect(calls(fn)).not.toContain(`DELETE /api/digests/${enc(R1)}`);
    await confirmIn(wrapper, "[data-test=actions]");
    expect(calls(fn)).toContain(`DELETE /api/digests/${enc(R1)}`);
    expect(router.currentRoute.value.path).toBe("/digests");
  });

  it("shows not-found for an unknown run", async () => {
    mockApi({});
    const { wrapper } = await mountApp(`/digests/${R1}`, spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});

describe("digests elsewhere", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the latest digest on the dashboard", async () => {
    const fn = mockApi({ "GET /api/digests?limit=1": { body: { items: [digestSummary(R1, { title: "Morning run", summary: "Calm" })], total: 9 } } });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(pageCalls(fn)).toContain("GET /api/digests?limit=1");
    const latest = wrapper.find("[data-test=latest-digest]");
    expect(latest.find("[data-test=title]").attributes("href")).toBe(`/digests/${R1}`);
    expect(latest.find("[data-test=title]").text()).toBe("Morning run");
    expect(latest.find("[data-test=summary]").text()).toBe("Calm");
  });

  it("shows nothing on the dashboard without a digest", async () => {
    mockApi({ "GET /api/digests?limit=1": { body: page([]) } });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=latest-digest]").exists()).toBe(false);
  });

  it("lists the digests linking a series", async () => {
    mockApi({
      "GET /api/series/cnb": { body: series("cnb", { backlinks: [{ kind: "digest", key: R1, title: "Morning run" }], backlinks_total: 1 }) },
    });
    const { wrapper } = await mountApp("/series/cnb", spaceCtx("viewer"));
    const link = wrapper.find("[data-test=backlinks] a");
    expect(link.attributes("href")).toBe(`/digests/${R1}`);
    expect(wrapper.find("[data-test=backlinks]").text()).toContain("digest");
  });

  it("opens a digest hit of the search", async () => {
    mockApi({
      "GET /api/search?q=calm&kind=digest&offset=0&limit=20": {
        body: { items: [{ space: "acme", kind: "digest", key: R1, title: "Morning run", snippet: "", rank: 1, updated_at: R1 }], total: 1 },
      },
    });
    const { wrapper } = await mountApp("/search?q=calm&kind=digest", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=hit] a").attributes("href")).toBe(`/digests/${R1}`);
    expect(wrapper.find("[data-test=filter-kind]").text()).toContain("digest");
  });
});
