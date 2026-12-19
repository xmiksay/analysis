import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { clearRenderCache } from "@/markdown/blocks";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { page, series, topic, topicDetail } from "@/test/content";

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><title>chart</title></svg>';
const written = (n: number) => ({ body: { written: n, created: n, point_count: n } });

describe("CSV import", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("previews the rows, creates an unknown series on request and writes ≤ 10 000 points per request", async () => {
    const posts: Record<string, number[]> = {};
    const post = (slug: string) => (body: unknown) => {
      const n = (body as { points: unknown[] }).points.length;
      (posts[slug] ??= []).push(n);
      return written(n);
    };
    const puts: unknown[] = [];
    const fn = mockApi({
      "GET /api/series/old": { body: series("old") },
      "PUT /api/series/new": (body) => {
        puts.push(body);
        return { status: 201, body: series("new", { name: "new", unit: "" }) };
      },
      "POST /api/series/old/points": post("old"),
      "POST /api/series/new/points": post("new"),
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    const rows = Array.from({ length: 10_001 }, (_, i) => `${new Date(Date.UTC(2000, 0, 1 + i)).toISOString().slice(0, 10)};${i}.5;${i < 2 ? "7" : ""}`);
    await wrapper.find("[data-test=text]").setValue(`date;old;new\n${rows.join("\n")}\n`);
    await flushPromises();
    expect(pageCalls(fn)).toEqual(["GET /api/series/old", "GET /api/series/new"]);
    expect(wrapper.find("[data-test=summary]").text()).toBe("Rows: 10,001 · series: 2 · separator ;");
    expect(wrapper.find("[data-test=column-old] [data-test=exists]").exists()).toBe(true);
    expect(wrapper.find("[data-test=column-new] [data-test=unknown]").exists()).toBe(true);
    expect(wrapper.findAll("[data-test=sample] tbody tr")).toHaveLength(10);
    expect(wrapper.find("[data-test=start]").text()).toBe("Import 10,003 points into 2 series");

    await wrapper.find("[data-test=start]").trigger("click");
    await flushPromises();
    expect(puts).toEqual([{ name: "new" }]);
    expect(posts).toEqual({ old: [10_000, 1], new: [2] });
    expect(wrapper.find("[data-test=result-old]").text()).toBe("old: written 10,001 (new 10,001) · points: 1");
    expect(wrapper.find("[data-test=result-new]").text()).toBe("new: created · written 2 (new 2) · points: 2");
    expect(wrapper.find("[data-test=progress]").text()).toContain("Points sent: 10,003 / 10,003");
  });

  it("skips an unknown series when asked and reports a failed write", async () => {
    const fn = mockApi({
      "GET /api/series/old": { body: series("old") },
      "POST /api/series/old/points": { status: 422, body: { code: "too_many_points" } },
    });
    const { wrapper } = await mountApp("/import/series", spaceCtx("editor"));
    await wrapper.find("[data-test=text]").setValue("date,old,new\n2026-01-01,1,2\n");
    await flushPromises();
    await wrapper.find("[data-test=column-new] [data-test=skip]").setValue(true);
    expect(wrapper.find("[data-test=start]").text()).toBe("Import 1 points into 1 series");
    await wrapper.find("[data-test=start]").trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).not.toContain("PUT /api/series/new");
    expect(wrapper.find("[data-test=result-old] [data-test=result-error]").text()).toBe(
      "The series would hold more than 1 000 000 points: nothing was written.",
    );
  });

  it("lists the errors by line and writes nothing while there are any", async () => {
    mockApi({ "GET /api/series/a": { body: series("a") } });
    const { wrapper } = await mountApp("/import/series?series=a", spaceCtx("editor"));
    expect((wrapper.find("[data-test=text]").element as HTMLTextAreaElement).value).toBe("date,a\n");
    await wrapper.find("[data-test=text]").setValue("date,a\n2026-01-01,1\n01.02.2026,2\n2026-01-03,x\n");
    await flushPromises();
    expect(wrapper.findAll("[data-test=csv-error]").map((e) => e.text())).toEqual([
      'line 3: "01.02.2026" is not a date (YYYY-MM-DD) or an RFC 3339 time.',
      'line 4 · a: "x" is not a number.',
    ]);
    expect(wrapper.find("[data-test=start]").attributes("disabled")).toBeDefined();
  });

  it("is the editors'", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/import/series", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});

describe("topic series", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  const DETAIL = topicDetail("t", { series: [{ slug: "eur", name: "EUR", unit: "CZK" }] });

  it("shows each linked series with its last point and a chart of the last year", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: DETAIL },
      "GET /api/series/eur": { body: series("eur", { last: { ts: "2026-03-01T00:00:00Z", value: 24.5 } }) },
      "POST /api/render": { text: SVG },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("viewer"));
    const row = wrapper.find("[data-test=topic-series] [data-test=series-eur]");
    expect(row.find("a").attributes("href")).toBe("/series/eur");
    expect(row.find("[data-test=last]").text()).toBe("24.5 CZK 2026-03-01");
    expect(row.find("svg[role=img]").exists()).toBe(true);
    const render = fn.mock.calls.find(([url]) => url === "/api/render");
    expect(JSON.parse(String(render?.[1]?.body))).toEqual({ kind: "chart", source: "series: eur\nfrom: -1y\n" });
    expect(wrapper.find("[data-test=unlink]").exists()).toBe(false);
    expect(wrapper.find("[data-test=link-series]").exists()).toBe(false);
  });

  it("links and unlinks a series for an editor: its topics merged with this one", async () => {
    const puts: Record<string, unknown[]> = {};
    const put = (slug: string) => (body: unknown) => {
      (puts[slug] ??= []).push(body);
      return { body: series(slug) };
    };
    mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: DETAIL },
      "GET /api/series/eur": { body: series("eur", { topics: ["other", "t"] }) },
      "GET /api/series/usd": { body: series("usd", { topics: ["other"] }) },
      "PUT /api/series/eur": put("eur"),
      "PUT /api/series/usd": put("usd"),
      "POST /api/render": { text: SVG },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("editor"));
    await wrapper.find("[data-test=link-slug]").setValue("usd");
    await wrapper.find("[data-test=link-series]").trigger("submit");
    await flushPromises();
    expect(puts.usd).toEqual([{ topics: ["other", "t"] }]);
    await wrapper.find("[data-test=unlink]").trigger("click");
    await flushPromises();
    expect(puts.eur).toEqual([{ topics: ["other"] }]);
  });
});
