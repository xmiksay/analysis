import { afterEach, describe, expect, it, vi } from "vitest";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { analysisSummary, feed, newsSummary, page, topic } from "@/test/content";

describe("dashboard", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is the space's home: work queue, feed errors, recent analyses and news", async () => {
    mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/work-queue": {
        body: {
          new_news: 7,
          stale: [
            { topic: "t", kind: "page", page: "p", exists: true, newer_analyses: 2 },
            { topic: "t", kind: "review", page: null, exists: false, newer_analyses: 1 },
          ],
        },
      },
      "GET /api/news?status=new&sort=published_asc&limit=5": { body: page([newsSummary("u1")]) },
      "GET /api/news?limit=8": { body: page([newsSummary("r1"), newsSummary("r2")]) },
      "GET /api/analyses?limit=8": { body: page([analysisSummary("a")]) },
      "GET /api/feeds": { body: page([feed("ok"), feed("bad", { last_error: "HTTP 500", consecutive_failures: 3 })]) },
    });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=new-news]").text()).toBe("Untriaged news: 7");
    expect(wrapper.find("[data-test=work-queue] [data-test=news-u1]").exists()).toBe(true);
    const stale = wrapper.findAll("[data-test=stale] a");
    expect(stale.map((a) => [a.text(), a.attributes("href")])).toEqual([
      ["T / p", "/topics/t/overview/p"],
      ["T / review", "/topics/t"],
    ]);
    expect(wrapper.find("[data-test=feed-errors]").text()).toContain("HTTP 500");
    expect(wrapper.find("[data-test=feed-errors]").text()).not.toContain("Feed ok");
    expect(wrapper.findAll("[data-test=recent-news] article")).toHaveLength(2);
    expect(wrapper.find("[data-test=recent-analyses] [data-test=analysis-a]").exists()).toBe(true);
  });

  it("shows an API error", async () => {
    mockApi({
      "GET /api/work-queue": { status: 503, body: { code: "unavailable" } },
      "GET /api/news": { body: page([]) },
      "GET /api/analyses": { body: page([]) },
      "GET /api/feeds": { body: page([]) },
    });
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=error]").text()).toBe("Something went wrong. Please try again.");
  });
});

describe("search", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("asks for a text and does not search without one", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/search", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=prompt]").exists()).toBe(true);
    expect(calls(fn).some((c) => c.startsWith("GET /api/search"))).toBe(false);
  });

  it("shows ranked hits with escaped snippets and record links", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: page([topic("t")]) },
      "GET /api/search?q=chip&kind=overview&offset=0&limit=20": {
        body: {
          items: [
            { space: "acme", kind: "overview", key: "t/p", topic: "t", title: "P", snippet: "a <b>chip</b> <i>x</i>", rank: 1, updated_at: "2026-12-01T10:00:00Z" },
            { space: "acme", kind: "news", key: "n-1", title: "N", snippet: "", rank: 0.5, updated_at: "2026-12-01T10:00:00Z" },
          ],
          total: 2,
        },
      },
    });
    const { wrapper } = await mountApp("/search?q=chip&kind=overview", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/search?q=chip&kind=overview&offset=0&limit=20");
    const hits = wrapper.findAll("[data-test=hit]");
    expect(hits[0]!.find("a").attributes("href")).toBe("/topics/t/overview/p");
    expect(hits[0]!.find("a").text()).toBe("T / P");
    expect(hits[0]!.find("[data-test=snippet]").html()).toContain("a <mark>chip</mark> &lt;i&gt;x&lt;/i&gt;");
    expect(hits[1]!.find("a").attributes("href")).toBe("/news/n-1");
  });
});
