import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import type { Series } from "@/api/types";
import { SYNC_REFRESH_MS } from "@/content/connectors";
import { clearRenderCache } from "@/markdown/blocks";
import { useSeriesStore } from "@/stores/series";
import { mockApi, mountApp, pageCalls, spaceCtx, type Reply } from "@/test/helpers";
import { page, series, seriesSummary, topic } from "@/test/content";
import { arrive, confirmIn, fieldError, submit } from "@/test/forms";

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><title>chart</title></svg>';
const NO_POINTS = { body: { series: "s", unit: "", bucket: "none", points: [], truncated: false } };
const AT = "2026-12-20T22:31:00Z";

const FX = series("s", {
  unit: "CZK",
  connector: { kind: "arad", params: { indicator: "SMKH" }, transform: "yoy_pct" },
  attribution: { text: "Zdroj: ČNB ARAD", url: "https://www.cnb.cz/arad/" },
  sync: { backfill: true, in_progress: true, synced_at: AT, due_at: AT, error: "HTTP 503", points: 1234 },
});

/** The series page of `s` with the chart and points answered. */
function seriesPage(s: Series, more: Record<string, Reply | ((body: unknown) => Reply)> = {}) {
  return mockApi({
    "GET /api/series/s": { body: s },
    "POST /api/render": { text: SVG },
    "GET /api/series/s/points?limit=100": NO_POINTS,
    ...more,
  });
}

const charts = (fn: ReturnType<typeof mockApi>) =>
  fn.mock.calls.filter(([url]) => url === "/api/render").map(([, init]) => (JSON.parse(String(init?.body)) as { source: string }).source);

const text = (w: VueWrapper, sel: string) => w.find(sel).text();

describe("series connector section", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("shows a viewer the kind, params, transform, linked credit and sync state, without write actions", async () => {
    seriesPage(FX);
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    const c = "[data-test=connector]";
    expect(text(wrapper, `${c} [data-test=kind]`)).toBe("ČNB ARAD arad");
    expect(text(wrapper, `${c} [data-test=param-indicator]`)).toBe("SMKH");
    expect(text(wrapper, `${c} [data-test=transform]`)).toBe("Year-over-year change (%)");
    const a = wrapper.find(`${c} [data-test=attribution] a`);
    expect(a.text()).toBe("Zdroj: ČNB ARAD");
    expect(a.attributes("href")).toBe("https://www.cnb.cz/arad/");
    expect(a.attributes("target")).toBe("_blank");
    expect(a.attributes("rel")).toContain("noopener");
    expect(wrapper.find(`${c} [data-test=in-progress]`).exists()).toBe(true);
    expect(wrapper.find(`${c} [data-test=backfill-pending]`).exists()).toBe(true);
    expect(wrapper.find(`${c} [data-test=failed]`).exists()).toBe(true);
    expect(text(wrapper, `${c} [data-test=sync-error-text]`)).toBe("HTTP 503");
    expect(text(wrapper, `${c} [data-test=points-written]`)).toBe("1,234");
    expect(text(wrapper, `${c} [data-test=synced-at]`)).not.toBe("–");
    for (const t of ["connector-edit", "connector-remove", "sync-buttons"]) expect(wrapper.find(`${c} [data-test=${t}]`).exists()).toBe(false);
  });

  it.each([
    ["admin", "key_missing", true],
    ["owner", "key_unreadable", true],
    ["editor", "key_missing", false],
    ["admin", "HTTP 503", false],
  ] as const)("links a %s to the connector keys on %s: %s", async (role, error, shown) => {
    seriesPage(series("s", { ...FX, sync: { ...FX.sync!, error } }));
    const { wrapper } = await mountApp("/series/s", spaceCtx(role));
    const link = wrapper.find("[data-test=connector] [data-test=key-link]");
    expect(link.exists()).toBe(shown);
    if (shown) expect(link.attributes("href")).toBe("/settings?tab=connectors");
  });

  it("says when there is none and offers an editor to set one in the series form", async () => {
    seriesPage(series("s"));
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    expect(wrapper.find("[data-test=no-connector]").exists()).toBe(true);
    expect(wrapper.find("[data-test=connector-edit]").attributes("href")).toBe("/series/s/edit");
    expect(wrapper.find("[data-test=connector-remove]").exists()).toBe(false);
    expect(wrapper.find("[data-test=sync-buttons]").exists()).toBe(false);
  });

  it("removes the connector after confirming (a merge write of null)", async () => {
    const puts: unknown[] = [];
    seriesPage(FX, {
      "PUT /api/series/s": (body) => {
        puts.push(body);
        return { body: series("s") };
      },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    await wrapper.find("[data-test=connector-remove] [data-test=confirm-open]").trigger("click");
    expect(text(wrapper, "[data-test=confirm-message]")).toContain("its points stay");
    await wrapper.find("[data-test=confirm-yes]").trigger("click");
    await flushPromises();
    expect(puts).toEqual([{ connector: null }]);
    expect(wrapper.find("[data-test=no-connector]").exists()).toBe(true);
  });

  it("starts a sync (202), says so and reads the series again once a moment later", async () => {
    const posts: unknown[] = [];
    let s = FX;
    const fn = seriesPage(FX, {
      "GET /api/series/s": () => ({ body: s }),
      "POST /api/series/s/sync": (body) => {
        posts.push(body);
        return { status: 202, body: { series: "s", backfill: false } };
      },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    await wrapper.find("[data-test=sync]").trigger("click");
    await flushPromises();
    expect(posts).toEqual([{ backfill: false }]);
    expect(text(wrapper, "[data-test=sync-queued]")).toContain("Sync started");
    const gets = () => pageCalls(fn).filter((c) => c === "GET /api/series/s").length;
    expect(gets()).toBe(1);
    s = { ...FX, sync: { ...FX.sync!, synced_at: "2026-12-24T10:00:00Z", error: null, in_progress: false, points: 7 } };
    await vi.advanceTimersByTimeAsync(SYNC_REFRESH_MS);
    await flushPromises();
    expect(gets()).toBe(2);
    expect(text(wrapper, "[data-test=points-written]")).toBe("7");
    expect(wrapper.find("[data-test=failed]").exists()).toBe(false);
    // A finished run: the chart is drawn again and the points reloaded.
    expect(charts(fn)).toHaveLength(2);
    expect(pageCalls(fn).filter((c) => c === "GET /api/series/s/points?limit=100")).toHaveLength(2);
  });

  it("compares the sync state with the one at the click, though the series was read again meanwhile", async () => {
    let s = FX;
    const fn = seriesPage(FX, {
      "GET /api/series/s": () => ({ body: s }),
      "POST /api/series/s/sync": { status: 202, body: { series: "s", backfill: false } },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    await wrapper.find("[data-test=sync]").trigger("click");
    await flushPromises();
    // The run ends and something else reads the series before the timer fires.
    s = { ...FX, sync: { ...FX.sync!, synced_at: "2026-12-24T10:00:00Z", in_progress: false } };
    await useSeriesStore().loadDetail("s");
    await vi.advanceTimersByTimeAsync(SYNC_REFRESH_MS);
    await flushPromises();
    expect(charts(fn)).toHaveLength(2);
    expect(pageCalls(fn).filter((c) => c === "GET /api/series/s/points?limit=100")).toHaveLength(2);
  });

  it("refreshes the sync state; a run that ended meanwhile redraws the chart and reloads the points", async () => {
    let s = FX;
    const fn = seriesPage(FX, { "GET /api/series/s": () => ({ body: s }) });
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    await wrapper.find("[data-test=refresh]").trigger("click");
    await flushPromises();
    // Nothing ran: only the series is read again.
    expect(charts(fn)).toHaveLength(1);
    s = { ...FX, sync: { ...FX.sync!, synced_at: "2026-12-24T10:00:00Z", points: 3 } };
    await wrapper.find("[data-test=refresh]").trigger("click");
    await flushPromises();
    expect(text(wrapper, "[data-test=points-written]")).toBe("3");
    expect(charts(fn)).toHaveLength(2);
    expect(pageCalls(fn).filter((c) => c === "GET /api/series/s/points?limit=100")).toHaveLength(2);
  });

  it("backfills after confirming", async () => {
    const posts: unknown[] = [];
    seriesPage(FX, {
      "POST /api/series/s/sync": (body) => {
        posts.push(body);
        return { status: 202, body: { series: "s", backfill: true } };
      },
    });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=backfill]");
    expect(posts).toEqual([{ backfill: true }]);
    expect(text(wrapper, "[data-test=sync-queued]")).toContain("Backfill started");
  });

  it.each([
    [409, "sync_in_progress", "A sync of this series is running right now. Try again in a moment."],
    [422, "connector_required", "The series has no connector to sync."],
  ])("explains a refused sync (%i %s)", async (status, code, message) => {
    seriesPage(FX, { "POST /api/series/s/sync": { status, body: { code } } });
    const { wrapper } = await mountApp("/series/s", spaceCtx("editor"));
    await wrapper.find("[data-test=sync]").trigger("click");
    await flushPromises();
    expect(text(wrapper, "[data-test=sync-error]")).toBe(message);
    expect(wrapper.find("[data-test=sync-queued]").exists()).toBe(false);
  });
});

describe("series connector form", () => {
  afterEach(() => vi.unstubAllGlobals());

  const formPage = (s: Series, put: (body: unknown) => Reply) =>
    mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/series/s": { body: s },
      "PUT /api/series/s": put,
      "POST /api/render": { text: SVG },
      "GET /api/series/s/points?limit=100": NO_POINTS,
    });

  it("sets a connector: the params follow the kind, the whole connector is sent", async () => {
    const puts: unknown[] = [];
    formPage(series("s"), (body) => {
      puts.push(body);
      return { body: series("s") };
    });
    const { wrapper, router } = await mountApp("/series/s/edit", spaceCtx("editor"));
    const kind = wrapper.find("[data-test=connector-kind]");
    expect((kind.element as HTMLSelectElement).value).toBe("");
    await kind.setValue("cnb_repo");
    expect(wrapper.find("[data-test=no-params]").exists()).toBe(true);
    await kind.setValue("cnb_fx");
    await wrapper.find("[data-test=param-currency]").setValue("eur");
    await kind.setValue("cnb_pribor");
    expect(wrapper.find("[data-test=param-currency]").exists()).toBe(false);
    expect(wrapper.findAll("[data-test=param-tenor] option").map((o) => o.text())).toContain("9m");
    await wrapper.find("[data-test=param-tenor]").setValue("3m");
    await wrapper.find("[data-test=connector-transform]").setValue("yoy_pct");
    await submit(wrapper, "series-form");
    expect(puts).toEqual([{ connector: { kind: "cnb_pribor", params: { tenor: "3m" }, transform: "yoy_pct" } }]);
    await arrive(router, "/series/s");
  });

  it("changes a stored connector (no 'none': removing is the series page's) and leaves it out when unchanged", async () => {
    const puts: unknown[] = [];
    formPage(FX, (body) => {
      puts.push(body);
      return { body: FX };
    });
    const { wrapper } = await mountApp("/series/s/edit", spaceCtx("editor"));
    expect(wrapper.findAll("[data-test=connector-kind] option").map((o) => o.attributes("value"))).not.toContain("");
    await wrapper.find("[data-test=name]").setValue("Mortgages");
    await submit(wrapper, "series-form");
    expect(puts).toEqual([{ name: "Mortgages" }]);
  });

  it("shows the server's connector errors next to their fields", async () => {
    formPage(FX, () => ({ status: 422, body: { code: "validation", fields: { "connector.params.indicator": "invalid" } } }));
    const { wrapper } = await mountApp("/series/s/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=param-indicator]").setValue("bad code!");
    await submit(wrapper, "series-form");
    expect(fieldError(wrapper, "connector.params.indicator")).toBe("Enter letters, digits or _ (at most 60).");
    expect(text(wrapper, "[data-test=form-error]")).toBe("Check the entered values.");
  });

  it("falls back to the generic reason of a param without its own message", async () => {
    formPage(series("s"), () => ({ status: 422, body: { code: "validation", fields: { "connector.params.currency": "required" } } }));
    const { wrapper } = await mountApp("/series/s/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=connector-kind]").setValue("cnb_fx");
    await submit(wrapper, "series-form");
    expect(fieldError(wrapper, "connector.params.currency")).toBe("Fill in the required field.");
  });
});

describe("series charts and list markers", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  const OHLC = { ts: "2026-12-23T00:00:00Z", value: 10, open: 9, high: 11, low: 8, close: 10, volume: 1000 };

  it("offers candles with volume bars for a series with OHLC data", async () => {
    const fn = seriesPage(series("s", { unit: "USD", last: OHLC }));
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    expect(charts(fn)).toEqual(["series: s\nfrom: -1y\n"]);
    await wrapper.find("[data-test=style]").setValue("true");
    await flushPromises();
    expect(charts(fn).at(-1)).toBe("series: s\nfrom: -1y\nstyle: candle\nbars: s.volume\n");
  });

  it("draws a % series as steps, with no candle choice", async () => {
    const fn = seriesPage(series("s", { unit: "%", last: { ts: AT, value: 3.5 } }));
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=style]").exists()).toBe(false);
    expect(charts(fn)).toEqual(["series: s\nfrom: -1y\nstyle: step\n"]);
  });

  it("opens a chart's credit link in a new tab", async () => {
    const credit = '<svg xmlns="http://www.w3.org/2000/svg"><title>c</title><a href="https://www.cnb.cz/arad/"><text>Zdroj: ČNB ARAD</text></a></svg>';
    seriesPage(FX, { "POST /api/render": { text: credit } });
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    const a = wrapper.find("[data-test=series-chart] svg a");
    expect(a.attributes("target")).toBe("_blank");
    expect(a.attributes("rel")).toBe("noopener noreferrer nofollow");
  });

  it("marks the connector's kind and a failed sync in the list", async () => {
    mockApi({
      "GET /api/series": {
        body: page([
          seriesSummary("a", { connector: { kind: "fred", params: { id: "DGS10" }, transform: "none" }, sync: { backfill: false, in_progress: false, error: "key_missing" } }),
          seriesSummary("b", { connector: { kind: "cnb_fx", params: { currency: "EUR" }, transform: "none" }, sync: { backfill: false, in_progress: false, error: null } }),
          seriesSummary("c"),
        ]),
      },
    });
    const { wrapper } = await mountApp("/series", spaceCtx("viewer"));
    const row = (s: string) => wrapper.find(`[data-test=series-${s}]`);
    expect(row("a").find("[data-test=connector-kind]").text()).toBe("fred");
    expect(row("a").find("[data-test=sync-failed]").attributes("title")).toBe("key_missing");
    expect(row("b").find("[data-test=connector-kind]").text()).toBe("cnb_fx");
    expect(row("b").find("[data-test=sync-failed]").exists()).toBe(false);
    expect(row("c").find("[data-test=connector-kind]").exists()).toBe(false);
  });
});
