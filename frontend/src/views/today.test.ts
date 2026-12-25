import { afterEach, describe, expect, it, vi } from "vitest";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { digestSummary, page, snapshotRow } from "@/test/content";

const RUN = "2026-12-24T06:00:00Z";
const PINNED = "GET /api/series/snapshot?pinned=true&spark=true";
const snapshot = (rows: ReturnType<typeof snapshotRow>[]) => ({ body: { as_of: RUN, rows, total: rows.length, truncated: false } });

describe("today", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the latest digest and the pinned series with their 1d change and sparkline", async () => {
    const fn = mockApi({
      "GET /api/digests?limit=1": { body: page([digestSummary(RUN, { title: "Morning run", summary: "All **calm**" })]) },
      [PINNED]: snapshot([snapshotRow("cnb", { name: "CNB rate", polarity: "up_bad", change_1d: 0.25, change_1m: -1, spark: [1, 2, 3] })]),
    });
    const { wrapper } = await mountApp("/today", spaceCtx("viewer"));
    expect(pageCalls(fn)).toEqual(expect.arrayContaining(["GET /api/digests?limit=1", PINNED]));
    expect(wrapper.find("h1").text()).toBe("Today");
    expect(wrapper.find("[data-test=date]").text()).not.toBe("");

    const digest = wrapper.find("[data-test=latest-digest]");
    expect(digest.find("[data-test=title]").attributes("href")).toBe(`/digests/${RUN}`);
    expect(digest.find("[data-test=title]").text()).toBe("Morning run");
    expect(digest.find("[data-test=run]").text()).toMatch(/^run /);
    expect(digest.find("[data-test=summary] strong").text()).toBe("calm");

    const row = wrapper.find("[data-test=pinned-cnb]");
    expect(row.find("a").attributes("href")).toBe("/series/cnb");
    expect(row.find("[data-test=last]").text()).not.toBe("–");
    const changes = row.findAll("[data-test=change]");
    expect(changes).toHaveLength(1);
    expect(changes[0]!.attributes("data-tone")).toBe("bad");
    expect(row.find("[data-test=spark]").attributes("width")).toBe("60");
    expect(row.find("[data-test=m1]").exists()).toBe(false);
    expect(wrapper.find("[data-test=dashboard-link]").attributes("href")).toBe("/");
  });

  it("is in the menu", async () => {
    mockApi({ "GET /api/digests?limit=1": { body: page([]) }, [PINNED]: snapshot([]) });
    const { wrapper } = await mountApp("/today", spaceCtx("viewer"));
    const link = wrapper.find("[data-test=nav] a[href='/today']");
    expect(link.text()).toBe("Today");
    expect(link.attributes("aria-current")).toBe("page");
  });

  it("keeps the page when a widget fails", async () => {
    mockApi({ "GET /api/digests?limit=1": { status: 503, body: { code: "busy" } }, [PINNED]: snapshot([]) });
    const { wrapper } = await mountApp("/today", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=digest-error]").exists()).toBe(true);
    expect(wrapper.find("[data-test=dashboard-link]").exists()).toBe(true);
  });

  it("keeps the dashboard's markets widget in full", async () => {
    mockApi({ [PINNED]: snapshot([snapshotRow("cnb", { change_1d: 0.25, change_1m: -1, spark: [1, 2, 3] })]) });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.findAll("[data-test=pinned-cnb] [data-test=change]")).toHaveLength(2);
  });
});
