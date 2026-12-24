import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { clearRenderCache } from "@/markdown/blocks";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { page, topic, topicDetail } from "@/test/content";

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><title>chart</title></svg>';

describe("topic series", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  const DETAIL = topicDetail("t", { series: [{ slug: "eur", name: "EUR", unit: "CZK", last: { ts: "2026-03-01T00:00:00Z", value: 24.5 } }] });

  it("shows each linked series with its last point and a chart of the last year", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: DETAIL },
      "POST /api/render": { text: SVG },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("viewer"));
    const row = wrapper.find("[data-test=topic-series] [data-test=series-eur]");
    expect(row.find("a").attributes("href")).toBe("/series/eur");
    expect(row.find("[data-test=last]").text()).toBe("24.5 CZK 2026-03-01");
    expect(row.find("svg[role=img]").exists()).toBe(true);
    expect(pageCalls(fn).filter((c) => c.startsWith("GET /api/series"))).toEqual([]);
    const render = fn.mock.calls.find(([url]) => url === "/api/render");
    expect(JSON.parse(String(render?.[1]?.body))).toEqual({ kind: "chart", source: "series: eur\nfrom: -1y\n" });
    expect(wrapper.find("[data-test=unlink]").exists()).toBe(false);
    expect(wrapper.find("[data-test=link-series]").exists()).toBe(false);
  });

  it("draws a % series (a rate) as steps", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: topicDetail("t", { series: [{ slug: "repo", name: "Repo", unit: "%", last: null }] }) },
      "POST /api/render": { text: SVG },
    });
    await mountApp("/topics/t", spaceCtx("viewer"));
    const render = fn.mock.calls.find(([url]) => url === "/api/render");
    expect(JSON.parse(String(render?.[1]?.body))).toEqual({ kind: "chart", source: "series: repo\nfrom: -1y\nstyle: step\n" });
  });

  it("links and unlinks one topic of a series for an editor, then reloads the topic", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: DETAIL },
      "PUT /api/series/usd/topics/t": { status: 204 },
      "DELETE /api/series/eur/topics/t": { status: 204 },
      "POST /api/render": { text: SVG },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("editor"));
    await wrapper.find("[data-test=link-slug]").setValue("usd");
    await wrapper.find("[data-test=link-series]").trigger("submit");
    await flushPromises();
    await wrapper.find("[data-test=unlink]").trigger("click");
    await flushPromises();
    const writes = pageCalls(fn).filter((c) => !c.startsWith("GET") && !c.startsWith("POST /api/render"));
    expect(writes).toEqual(["PUT /api/series/usd/topics/t", "DELETE /api/series/eur/topics/t"]);
    expect(pageCalls(fn).filter((c) => c === "GET /api/topics/t")).toHaveLength(3);
    expect((wrapper.find("[data-test=link-slug]").element as HTMLInputElement).value).toBe("");
  });

  it("reports a failed link and keeps the slug", async () => {
    mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/topics/t": { body: DETAIL },
      "PUT /api/series/nope/topics/t": { status: 404, body: { code: "not_found" } },
      "PUT /api/series/full/topics/t": { status: 422, body: { code: "validation", fields: { topics: "too_many" } } },
      "POST /api/render": { text: SVG },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("editor"));
    await wrapper.find("[data-test=link-slug]").setValue("nope");
    await wrapper.find("[data-test=link-series]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=link-series] [role=alert]").text()).toBe("Not found.");
    expect((wrapper.find("[data-test=link-slug]").element as HTMLInputElement).value).toBe("nope");
    await wrapper.find("[data-test=link-slug]").setValue("full");
    await wrapper.find("[data-test=link-series]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=link-series] [role=alert]").text()).toBe("A series can be linked to at most 100 topics.");
  });
});
