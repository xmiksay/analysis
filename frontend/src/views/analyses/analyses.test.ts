import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { analysisSummary, analysisView, page, tag } from "@/test/content";

describe("analyses", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows a timeline grouped by the day of the last update", async () => {
    mockApi({
      "GET /api/analyses?offset=0&limit=50": {
        body: page([
          analysisSummary("a", { updated_at: "2026-12-03T12:00:00Z" }),
          analysisSummary("b", { updated_at: "2026-12-03T09:00:00Z", status: "superseded" }),
          analysisSummary("c", { updated_at: "2026-11-20T12:00:00Z", tags: ["ai"] }),
        ]),
      },
      "GET /api/tags": { body: page([tag("ai")]) },
    });
    const { wrapper } = await mountApp("/analyses", spaceCtx("viewer"));
    const days = wrapper.findAll("[data-test=timeline] > li");
    expect(days.map((d) => d.findAll("article").length)).toEqual([2, 1]);
    expect(wrapper.find("[data-test=analysis-b]").text()).toContain("superseded");
    expect(wrapper.find("[data-test=analysis-c] [data-test=tags]").text()).toBe("Tag ai");
  });

  it("filters by the URL query", async () => {
    const fn = mockApi({});
    const { wrapper, router } = await mountApp("/analyses?status=any&relevance=high", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/analyses?status=any&relevance=high&offset=0&limit=50");
    await wrapper.find("[data-test=filter-impact]").setValue("negative");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({ status: "any", relevance: "high", impact: "negative" });
    expect(calls(fn)).toContain("GET /api/analyses?status=any&relevance=high&impact=negative&offset=0&limit=50");
  });

  it("shows a full analysis", async () => {
    mockApi({
      "GET /api/analyses/a": {
        body: analysisView("a", {
          body: "Read [it](https://x.cz/n) and [b](/analyses/b).",
          keywords: ["chips", "tsmc"],
          supersedes: "old",
          superseded_by: ["new"],
          sources: [{ url: "https://x.cz/s", title: "Src", domain: "x.cz", relevance: "primary" }],
          news: [{ id: "n-1", title: "N", url: "https://x.cz/n" }],
          linked_news: [{ id: "n-1", title: "N", url: "https://x.cz/n" }],
          backlinks: [{ kind: "review", key: "t", title: "T" }],
          backlinks_total: 1,
        }),
      },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Analysis a");
    expect(wrapper.find("[data-test=keywords]").text()).toBe("Keywords: chips, tsmc");
    expect(wrapper.find("[data-test=supersedes] a").attributes("href")).toBe("/analyses/old");
    expect(wrapper.find("[data-test=superseded-by] a").attributes("href")).toBe("/analyses/new");
    expect(wrapper.find("[data-test=source-relevance]").text()).toBe("primary");
    expect(wrapper.find("[data-test=news] a").attributes("href")).toBe("/news/n-1");
    const body = wrapper.find("[data-test=body]");
    expect(body.findAll("a").map((a) => a.attributes("href"))).toEqual(["/news/n-1", "https://x.cz/n", "/analyses/b"]);
    expect(wrapper.find("[data-test=backlinks] a").attributes("href")).toBe("/topics/t/review");
  });

  it("follows an internal link of the body in the SPA", async () => {
    mockApi({
      "GET /api/analyses/a": { body: analysisView("a", { body: "[b](/analyses/b)" }) },
      "GET /api/analyses/b": { body: analysisView("b") },
    });
    const { wrapper, router } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await wrapper.find("[data-test=body] a").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.path).toBe("/analyses/b");
    expect(wrapper.find("[data-test=heading]").text()).toBe("Analysis b");
  });

  it("shows not-found for an unknown analysis", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/analyses/gone", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
