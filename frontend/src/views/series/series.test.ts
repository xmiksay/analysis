import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { clearRenderCache } from "@/markdown/blocks";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { page, series, seriesSummary, topic } from "@/test/content";
import { arrive, confirmIn, submit } from "@/test/forms";

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><title>chart</title></svg>';
const POINTS = (ts: string[], truncated = false) => ({
  body: { series: "s", unit: "CZK", bucket: "none", points: ts.map((t, i) => ({ ts: t, value: i + 0.5 })), truncated },
});

/** The list's requests (its filter bar loads the tags too). */
const listCalls = (fn: ReturnType<typeof mockApi>) => pageCalls(fn).filter((c) => c !== "GET /api/tags");

/** The chart sources sent to `POST /api/render`. */
const charts = (fn: ReturnType<typeof mockApi>) =>
  fn.mock.calls.filter(([url]) => url === "/api/render").map(([, init]) => (JSON.parse(String(init?.body)) as { source: string }).source);

describe("series list", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  it("lists the series with unit, topics, point count and last point; a viewer gets no write actions", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/series": {
        body: page([
          seriesSummary("a", { topics: ["t"], point_count: 1234, last: { ts: "2026-03-01T00:00:00Z", value: 24.5 } }),
          seriesSummary("b", { unit: "", last: null }),
        ]),
      },
    });
    const { wrapper } = await mountApp("/series", spaceCtx("viewer"));
    expect(listCalls(fn)).toEqual(["GET /api/series?offset=0&limit=50"]);
    expect(wrapper.find("h1").text()).toBe("Series");
    const a = wrapper.find("[data-test=series-a]");
    expect(a.find("[data-test=name]").attributes("href")).toBe("/series/a");
    expect(a.find("[data-test=unit]").text()).toBe("CZK");
    expect(a.find("[data-test=topics] a").text()).toBe("T");
    expect(a.find("[data-test=count]").text()).toBe("1,234");
    expect(a.find("[data-test=last]").text()).toBe("24.5 CZK 2026-03-01");
    expect(wrapper.find("[data-test=series-b] [data-test=last]").text()).toBe("–");
    expect(wrapper.find("[data-test=new]").exists()).toBe(false);
    expect(wrapper.find("[data-test=import]").exists()).toBe(false);
  });

  it("filters by topic and offers create and import to an editor", async () => {
    const fn = mockApi({ "GET /api/topics": { body: page([topic("t")]) }, "GET /api/series": { body: page([]) } });
    const { wrapper } = await mountApp("/series?topic=t", spaceCtx("editor"));
    expect(listCalls(fn)).toEqual(["GET /api/series?topic=t&offset=0&limit=50"]);
    expect(wrapper.find("[data-test=none]").exists()).toBe(true);
    expect(wrapper.find("[data-test=new]").attributes("href")).toBe("/new/series");
    expect(wrapper.find("[data-test=import]").attributes("href")).toBe("/import/series");
  });
});

describe("series detail", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  const S = series("s", {
    name: "EUR",
    point_count: 3,
    description: "**rates**",
    first: { ts: "2026-01-01T00:00:00Z", value: 1 },
    last: { ts: "2026-01-03T10:30:00Z", value: 2 },
  });

  it("shows the metadata, a chart with its period and bucket, the points newest first and older ones on demand", async () => {
    const fn = mockApi({
      "GET /api/series/s": { body: S },
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": POINTS(["2026-01-02T00:00:00Z", "2026-01-03T10:30:00Z"], true),
      "GET /api/series/s/points?to=2026-01-02T00%3A00%3A00Z&limit=101": POINTS(["2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z"]),
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("EUR");
    expect(wrapper.find("[data-test=unit]").text()).toBe("unit CZK");
    expect(wrapper.find("[data-test=range] [data-test=last]").text()).toBe("2 CZK · 2026-01-03 10:30 UTC");
    expect(wrapper.find("[data-test=description] strong").text()).toBe("rates");
    expect(wrapper.find("[data-test=series-chart] svg[role=img]").exists()).toBe(true);
    expect(charts(fn)).toEqual(["series: s\nfrom: -1y\n"]);

    await wrapper.find("[data-test=period]").setValue("all");
    await wrapper.find("[data-test=bucket]").setValue("week");
    await flushPromises();
    expect(charts(fn).at(-1)).toBe("series: s\nbucket: week\n");

    const rows = () => wrapper.findAll("[data-test=point]").map((r) => r.text());
    expect(rows()).toEqual(["2026-01-03 10:30 UTC1.5 CZK", "2026-01-020.5 CZK"]);
    await wrapper.find("[data-test=older]").trigger("click");
    await flushPromises();
    expect(rows()).toEqual(["2026-01-03 10:30 UTC1.5 CZK", "2026-01-020.5 CZK", "2026-01-010.5 CZK"]);
    expect(wrapper.find("[data-test=older]").exists()).toBe(false);
    expect(wrapper.find("[data-test=edit]").exists()).toBe(false);
    expect(wrapper.find("[data-test=delete-points]").exists()).toBe(false);
  });

  it("deletes a period after confirming, then reloads the points and redraws the chart", async () => {
    let shown = ["2026-01-01T00:00:00Z", "2026-01-03T10:30:00Z"];
    const fn = mockApi({
      "GET /api/series/s": { body: S },
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": () => POINTS(shown),
      "DELETE /api/series/s/points": () => {
        shown = ["2026-01-03T10:30:00Z"];
        return { body: { deleted: 1, point_count: 1 } };
      },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    await wrapper.find("[data-test=delete-points] [data-test=from]").setValue("2020-01-01");
    await confirmIn(wrapper, "[data-test=delete-points]");
    expect(pageCalls(fn)).toContain("DELETE /api/series/s/points?from=2020-01-01");
    expect(wrapper.find("[data-test=deleted]").text()).toBe("Deleted points: 1.");
    expect(pageCalls(fn).filter((c) => c === "GET /api/series/s/points?limit=100")).toHaveLength(2);
    expect(wrapper.findAll("[data-test=point]")).toHaveLength(1);
    // The same source drawn again: the client's cached chart was dropped by the write.
    expect(charts(fn)).toEqual(["series: s\nfrom: -1y\n", "series: s\nfrom: -1y\n"]);
  });

  it("shows a bound's error in the period form's words", async () => {
    mockApi({
      "GET /api/series/s": { body: S },
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": POINTS([]),
      "DELETE /api/series/s/points": { status: 422, body: { code: "validation", fields: { to: "before_from" } } },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    await wrapper.find("[data-test=delete-points] [data-test=to]").setValue("2000-01-01");
    await confirmIn(wrapper, "[data-test=delete-points]");
    expect(wrapper.find("[data-test=field-to] [data-test=field-error]").text()).toBe("The end is before the start.");
  });

  it("deletes the series after confirming", async () => {
    const fn = mockApi({
      "GET /api/series/s": { body: S },
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": POINTS([]),
      "DELETE /api/series/s": { status: 204 },
      "GET /api/series": { body: page([]) },
    });
    const { wrapper, router } = await mountApp("/series/s", spaceCtx("editor"));
    expect(wrapper.find("[data-test=edit]").attributes("href")).toBe("/series/s/edit");
    await confirmIn(wrapper, "[data-test=actions]");
    await arrive(router, "/series");
    expect(pageCalls(fn)).toContain("DELETE /api/series/s");
  });
});

describe("series form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("creates a series with the filled fields, its slug checked first", async () => {
    const puts: unknown[] = [];
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "PUT /api/series/eur-rate": (body) => {
        puts.push(body);
        return { status: 201, body: series("eur-rate") };
      },
    });
    const { wrapper, router } = await mountApp("/new/series", spaceCtx("editor"));
    await wrapper.find("[data-test=name]").setValue("EUR rate");
    expect((wrapper.find("[data-test=slug]").element as HTMLInputElement).value).toBe("eur-rate");
    await wrapper.find("[data-test=unit]").setValue("CZK");
    await wrapper.find("[data-test=topic-check-t]").setValue(true);
    await submit(wrapper, "series-form");
    expect(pageCalls(fn)).toContain("GET /api/series/eur-rate");
    expect(puts).toEqual([{ name: "EUR rate", unit: "CZK", topics: ["t"], pinned: false, polarity: "neutral" }]);
    await arrive(router, "/series/eur-rate");
  });

  it("edits only the changed fields; a cleared unit is null", async () => {
    const puts: unknown[] = [];
    mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/series/s": { body: series("s", { topics: ["t"] }) },
      "PUT /api/series/s": (body) => {
        puts.push(body);
        return { body: series("s", { unit: "" }) };
      },
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": POINTS([]),
    });
    const { wrapper, router } = await mountApp("/series/s/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=unit]").setValue("");
    await submit(wrapper, "series-form");
    expect(puts).toEqual([{ unit: null }]);
    await arrive(router, "/series/s");
  });

  it("is the editors'", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/new/series", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
