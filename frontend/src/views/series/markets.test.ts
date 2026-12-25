import { afterEach, describe, expect, it, vi } from "vitest";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { page, series, seriesSummary, snapshotRow, topic } from "@/test/content";
import { arrive, submit } from "@/test/forms";

const AS_OF = "2026-12-24T09:30:00Z";
const snapshot = (rows: ReturnType<typeof snapshotRow>[], total = rows.length) => ({
  body: { as_of: AS_OF, rows, total, truncated: total > rows.length },
});

const TOPICS = { body: page([topic("trhy"), topic("cnb", { parent_id: "id-trhy" })]) };

describe("markets overview", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reads one snapshot with sparklines and groups it along the topic tree", async () => {
    const fn = mockApi({
      "GET /api/topics": TOPICS,
      "GET /api/series/snapshot?spark=true": snapshot([
        snapshotRow("repo", {
          name: "Repo",
          unit: "%",
          change_unit: "pp",
          change_1d: 0,
          change_1m: -0.25,
          last_change: "2026-11-05T00:00:00Z",
          topics: [{ slug: "cnb", title: "CNB" }],
          spark: [4, 3.75, 3.5],
        }),
        snapshotRow("nvda", { name: "Nvidia", change_1d: 1.5, change_1y: -10, volume_ratio: 2.29, max_gap_pct: 5.56, max_gap_at: "2026-12-04T00:00:00Z", spark: [] }),
      ]),
    });
    const { wrapper } = await mountApp("/markets", spaceCtx("viewer"));
    expect(pageCalls(fn).filter((c) => c.startsWith("GET /api/series"))).toEqual(["GET /api/series/snapshot?spark=true"]);
    expect(wrapper.find("h1").text()).toBe("Markets");
    expect(wrapper.find("[data-test=as-of]").text()).toContain("as of");
    const groups = wrapper.findAll("[data-test^=group-]").map((g) => g.attributes("data-test"));
    expect(groups).toEqual(["group-trhy", "group-cnb", "group-other"]);
    const heading = wrapper.find("[data-test=group-cnb] [data-test=heading]");
    expect(heading.text()).toBe("TRHY›CNB");
    expect(heading.findAll("a").map((a) => a.attributes("href"))).toEqual(["/topics/trhy", "/topics/cnb"]);
    expect(wrapper.find("[data-test=group-other] [data-test=heading]").text()).toBe("Other");

    const repo = wrapper.find("[data-test=row-repo]");
    expect(repo.find("[data-test=name]").attributes("href")).toBe("/series/repo");
    expect(repo.find("[data-test=last-change]").text()).toBe("changed 2026-11-05");
    expect(repo.find("[data-test=d1]").text()).toBe("→ 0.00 pp");
    expect(repo.find("[data-test=m1] [data-dir]").attributes("data-dir")).toBe("down");
    expect(repo.find("[data-test=m1]").text()).toBe("↓ −0.25 pp");
    expect(repo.find("[data-test=spark-cell] [data-test=spark]").attributes("aria-label")).toBe("Repo: the last close of each week, 3 weeks");
    expect(repo.find("[data-test=spark-cell] [data-test=spark] path").attributes("d")).toMatch(/^M1,/);

    // Neutral by default: muted both ways, the arrow kept.
    expect(repo.find("[data-test=m1] [data-tone]").attributes("data-tone")).toBe("neutral");

    const nvda = wrapper.find("[data-test=row-nvda]");
    expect(nvda.find("[data-test=d1]").text()).toBe("↑ +1.50 %");
    expect(nvda.find("[data-test=y1]").text()).toBe("↓ −10.00 %");
    expect(nvda.find("[data-test=y5]").text()).toBe("–");
    expect(nvda.find("[data-test=y5]").classes()).toContain("hidden");
    // A phone (< sm) keeps name, last, 1d and the narrow sparkline; the rest shows from its breakpoint, header and
    // cells alike.
    const shown = wrapper.findAll("[data-test=group-cnb] th").filter((th) => !th.classes().includes("hidden"));
    expect(shown.map((th) => th.attributes("data-col"))).toEqual(["name", "last", "d1", "sparkNarrow"]);
    const narrow = repo.find("[data-test=spark-narrow-cell]");
    expect(narrow.classes()).toContain("md:hidden");
    expect(narrow.find("[data-test=spark]").attributes("width")).toBe("60");
    expect(nvda.find("[data-test=m1]").classes()).toEqual(expect.arrayContaining(["hidden", "sm:table-cell"]));
    expect(nvda.find("[data-test=y1]").classes()).toEqual(expect.arrayContaining(["hidden", "sm:table-cell"]));
    expect(nvda.find("[data-test=spark-cell]").classes()).toEqual(expect.arrayContaining(["hidden", "md:table-cell"]));
    // Whatever does not fit scrolls inside the table's box, which holds the changes' screen-reader text (`sr-only`,
    // absolutely positioned: without `relative` it escapes the box and widens the page).
    const box = wrapper.find("[data-test=markets-table]").element.parentElement!.classList;
    expect([box.contains("overflow-x-auto"), box.contains("relative")]).toEqual([true, true]);
    expect(nvda.find("[data-test=volume]").text()).toBe("2.29×");
    expect(nvda.find("[data-test=gap]").text()).toBe("+5.56 % 2026-12-04");
    expect(wrapper.find("[data-test=truncated]").exists()).toBe(false);
    expect(nvda.find("[data-test=no-spark]").exists()).toBe(true);
    // The overview is its own nav section, not also Series.
    expect(wrapper.find("[data-test=nav] [aria-current=page]").text()).toBe("Markets");
  });

  it("colors the changes by each series' polarity, with the arrow; no change stays neutral", async () => {
    mockApi({
      "GET /api/series/snapshot?spark=true": snapshot([
        snapshotRow("mortgage", { polarity: "up_bad", change_1d: 0.25, change_1m: -0.5, change_1y: 0 }),
        snapshotRow("gdp", { polarity: "up_good", change_1d: 1, change_1m: -2 }),
        snapshotRow("fx", { change_1d: 1, change_1m: -2 }),
      ]),
    });
    const { wrapper } = await mountApp("/markets", spaceCtx("viewer"));
    const tones = (slug: string) =>
      ["d1", "m1", "y1"].map((c) => {
        const el = wrapper.find(`[data-test=row-${slug}] [data-test=${c}] [data-test=change]`);
        return [el.attributes("data-tone"), el.text().slice(0, 1), el.classes().find((k) => k.startsWith("text-"))];
      });
    expect(tones("mortgage")).toEqual([
      ["bad", "↑", "text-red-700"],
      ["good", "↓", "text-green-700"],
      ["neutral", "→", "text-slate-600"],
    ]);
    expect(tones("gdp").slice(0, 2)).toEqual([
      ["good", "↑", "text-green-700"],
      ["bad", "↓", "text-red-700"],
    ]);
    expect(tones("fx").slice(0, 2)).toEqual([
      ["neutral", "↑", "text-slate-600"],
      ["neutral", "↓", "text-slate-600"],
    ]);
    // Good or bad also in words: a tooltip and screen-reader text; none when neutral.
    const words = (slug: string) =>
      ["d1", "m1", "y1"].map((c) => {
        const el = wrapper.find(`[data-test=row-${slug}] [data-test=${c}] [data-test=change]`);
        const sr = el.find("[data-test=tone]");
        return [el.attributes("title") ?? null, sr.exists() ? [sr.text(), sr.classes()] : null];
      });
    expect(words("mortgage")).toEqual([
      ["unfavourable", [", unfavourable", ["sr-only"]]],
      ["favourable", [", favourable", ["sr-only"]]],
      [null, null],
    ]);
    expect(words("fx").slice(0, 2)).toEqual([
      [null, null],
      [null, null],
    ]);
    expect(wrapper.find("[data-test=row-gdp] [data-test=d1]").text()).toBe("↑ +1.00 %, favourable");
  });

  it("says how many series a truncated snapshot leaves out", async () => {
    mockApi({ "GET /api/series/snapshot?spark=true": snapshot([snapshotRow("a")], 230) });
    const { wrapper } = await mountApp("/markets", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=truncated]").text()).toBe("229 of the 230 series are not shown (only the first 200 by slug fit).");
  });

  it("says when there are no series", async () => {
    mockApi({ "GET /api/series/snapshot?spark=true": snapshot([]) });
    const { wrapper } = await mountApp("/markets", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=none]").exists()).toBe(true);
  });
});

describe("dashboard markets widget", () => {
  afterEach(() => vi.unstubAllGlobals());

  const dashboard = (rows: ReturnType<typeof snapshotRow>[]) =>
    mockApi({
      "GET /api/work-queue": { body: { new_news: 0, stale: [], failed_series: [] } },
      "GET /api/news": { body: page([]) },
      "GET /api/analyses": { body: page([]) },
      "GET /api/feeds": { body: page([]) },
      "GET /api/series/snapshot?pinned=true&spark=true": snapshot(rows),
    });

  it("shows the pinned series with their changes and a link to the overview", async () => {
    dashboard([snapshotRow("eur", { name: "EUR", change_1d: -0.5, change_1m: 1, spark: [1, 2] })]);
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    const row = wrapper.find("[data-test=markets-widget] [data-test=pinned-eur]");
    expect(row.find("a").attributes("href")).toBe("/series/eur");
    expect(row.find("[data-test=last]").text()).toBe("25 CZK");
    expect(row.findAll("[data-test=change]").map((c) => c.text())).toEqual(["↓ −0.50 %", "↑ +1.00 %"]);
    expect(row.find("[data-test=spark]").attributes("width")).toBe("60");
    // One line on a phone: the name truncates, 1m only from sm.
    expect(row.classes()).not.toContain("flex-wrap");
    expect(row.find("[data-test=name]").classes()).toEqual(expect.arrayContaining(["min-w-0", "truncate"]));
    expect(row.find("[data-test=m1]").classes()).toEqual(expect.arrayContaining(["hidden", "sm:flex"]));
    // A grid item of the dashboard: it may shrink below its untruncated rows, or a phone page widens.
    expect(wrapper.find("[data-test=markets-widget]").classes()).toContain("min-w-0");
    expect(wrapper.find("[data-test=overview-link]").attributes("href")).toBe("/markets");
  });

  it("colors the widget's changes by polarity", async () => {
    dashboard([snapshotRow("rate", { polarity: "up_bad", change_1d: 0.1, change_1m: -0.2 }), snapshotRow("eur", { polarity: "up_good", change_1d: 0.1, change_1m: 0 })]);
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    const tones = (slug: string) => wrapper.findAll(`[data-test=pinned-${slug}] [data-test=change]`).map((c) => c.attributes("data-tone"));
    expect(tones("rate")).toEqual(["bad", "good"]);
    expect(tones("eur")).toEqual(["good", "neutral"]);
  });

  it("shows a failed read", async () => {
    mockApi({
      "GET /api/work-queue": { body: { new_news: 0, stale: [], failed_series: [] } },
      "GET /api/news": { body: page([]) },
      "GET /api/analyses": { body: page([]) },
      "GET /api/feeds": { body: page([]) },
      "GET /api/series/snapshot?pinned=true&spark=true": { status: 503, body: { code: "busy" } },
    });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=markets-error]").text()).toBe("The server is busy. Please try again.");
  });

  it("is hidden from a viewer without pinned series; an editor gets a hint", async () => {
    dashboard([]);
    const viewer = await mountApp("/", spaceCtx("viewer"));
    expect(viewer.wrapper.find("[data-test=markets-widget]").exists()).toBe(false);
    expect(viewer.wrapper.find("[data-test=pin-hint]").exists()).toBe(false);
    dashboard([]);
    const editor = await mountApp("/", spaceCtx("editor"));
    expect(editor.wrapper.find("[data-test=markets-widget]").exists()).toBe(false);
    expect(editor.wrapper.find("[data-test=pin-hint]").exists()).toBe(true);
  });
});

describe("a series' polarity", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is chosen in the edit form (a merge write of the field) and shown on the series page", async () => {
    const puts: unknown[] = [];
    let stored = series("s");
    mockApi({
      "GET /api/series/s": () => ({ body: stored }),
      "PUT /api/series/s": (body) => {
        puts.push(body);
        stored = series("s", { polarity: "up_bad" });
        return { body: stored };
      },
      "POST /api/render": { text: '<svg xmlns="http://www.w3.org/2000/svg"/>' },
      "GET /api/series/s/points?limit=100": { body: { series: "s", unit: "", bucket: "none", points: [], truncated: false } },
    });
    const { wrapper, router } = await mountApp("/series/s/edit", spaceCtx("editor"));
    const select = wrapper.find("[data-test=polarity]");
    expect((select.element as HTMLSelectElement).value).toBe("neutral");
    expect(select.findAll("option").map((o) => o.text())).toEqual(["neutral", "good", "bad"]);
    await select.setValue("up_bad");
    await submit(wrapper, "series-form");
    expect(puts).toEqual([{ polarity: "up_bad" }]);
    await arrive(router, "/series/s");
    expect(wrapper.find("[data-test=polarity]").text()).toBe("a rise is bad");
  });

  it("is neutral for a new series and not shown on its page", async () => {
    mockApi({
      "GET /api/series/s": { body: series("s") },
      "POST /api/render": { text: '<svg xmlns="http://www.w3.org/2000/svg"/>' },
      "GET /api/series/s/points?limit=100": { body: { series: "s", unit: "", bucket: "none", points: [], truncated: false } },
    });
    const created = await mountApp("/new/series", spaceCtx("editor"));
    expect((created.wrapper.find("[data-test=polarity]").element as HTMLSelectElement).value).toBe("neutral");
    const { wrapper } = await mountApp("/series/s", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=polarity]").exists()).toBe(false);
  });
});

describe("pinning a series", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("pins from the edit form (a merge write of the flag) and marks pinned series in the list", async () => {
    const puts: unknown[] = [];
    mockApi({
      "GET /api/series/s": { body: series("s") },
      "PUT /api/series/s": (body) => {
        puts.push(body);
        return { body: series("s", { pinned: true }) };
      },
      "POST /api/render": { text: '<svg xmlns="http://www.w3.org/2000/svg"/>' },
      "GET /api/series/s/points?limit=100": { body: { series: "s", unit: "", bucket: "none", points: [], truncated: false } },
      "GET /api/series": { body: page([seriesSummary("a", { pinned: true }), seriesSummary("b")]) },
    });
    const { wrapper, router } = await mountApp("/series/s/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=pinned]").setValue(true);
    await submit(wrapper, "series-form");
    expect(puts).toEqual([{ pinned: true }]);
    await arrive(router, "/series/s");

    await router.push("/series");
    await arrive(router, "/series");
    expect(wrapper.find("[data-test=series-a] [data-test=pinned]").text()).toBe("pinned");
    expect(wrapper.find("[data-test=series-b] [data-test=pinned]").exists()).toBe(false);
    expect(wrapper.find("[data-test=overview]").attributes("href")).toBe("/markets");
  });
});
