import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, pageView, topic, topicDetail, version } from "@/test/content";

const TOPICS = page([topic("t"), topic("kid", { parent_id: "id-t", parent: "t" })]);

describe("topic", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows children, overview pages with staleness and the review", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t": {
        body: topicDetail("t", {
          children: ["kid"],
          pages: [
            { slug: "p", title: "Page P", summary: "**sum**", position: 0, tags: [], updated_at: "2026-12-01T10:00:00Z", stale: true, newer_analyses: 2 },
            { slug: "q", title: "Page Q", summary: "", position: 1, tags: [], updated_at: "2026-12-01T10:00:00Z", stale: false, newer_analyses: 0 },
          ],
          review: { exists: true, stale: true, newer_analyses: 1, summary: "Rev", tags: [], updated_at: "2026-12-01T10:00:00Z" },
        }),
      },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("T");
    expect(wrapper.find("[data-test=children] a").text()).toBe("KID");
    expect(wrapper.find("[data-test=page-p] a").attributes("href")).toBe("/topics/t/overview/p");
    expect(wrapper.find("[data-test=page-p] [data-test=stale]").text()).toBe("stale · newer analyses: 2");
    expect(wrapper.find("[data-test=page-q] [data-test=stale]").exists()).toBe(false);
    expect(wrapper.find("[data-test=review-link]").attributes("href")).toBe("/topics/t/review");
    expect(wrapper.find("[data-test=review-stale]").exists()).toBe(true);
    expect(wrapper.find("[data-test=topic-analyses]").attributes("href")).toBe("/analyses?topic=t");
  });

  it("says when there is no review", async () => {
    mockApi({ "GET /api/topics/t": { body: topicDetail("t") } });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=review-link]").exists()).toBe(false);
    expect(wrapper.find("[data-test=review]").text()).toContain("No review yet.");
  });

  it("mutes a cross-space link of the description it may not open", async () => {
    const t = topicDetail("t", {
      cross_links: [{ path: "/@gone/analyses/x", space: "gone", kind: "analysis", key: "x", available: false }],
    });
    t.topic.description = "See [x](/@gone/analyses/x) and [y](/@pub/analyses/y).";
    mockApi({ "GET /api/topics/t": { body: t } });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("viewer"));
    const d = wrapper.find("[data-test=description]");
    expect(d.find("[data-test=unavailable]").text()).toMatch(/^x/);
    expect(d.find("a[href='/@pub/analyses/y']").exists()).toBe(true);
  });

  it("shows not-found for an unknown topic", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/topics/gone", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});

describe("overview page and review", () => {
  afterEach(() => vi.unstubAllGlobals());

  const base = "/api/topics/t/overview/p";
  const replies = {
    "GET /api/topics": { body: TOPICS },
    [`GET ${base}`]: { body: pageView("t", "p", { body: "line 1\nline 3", stale: true, newer_analyses: 3 }) },
    [`GET ${base}/versions`]: { body: page([version("v2", true), version("v1")]) },
    [`GET ${base}/versions/v2`]: { body: { ...version("v2", true), body: "line 1\nline 3\n" } },
    [`GET ${base}/versions/v1`]: { body: { ...version("v1"), body: "line 1\nline 2\n" } },
  };

  it("shows the page with its staleness and version list", async () => {
    mockApi(replies);
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Page p");
    expect(wrapper.find("[data-test=topic]").attributes("href")).toBe("/topics/t");
    expect(wrapper.find("[data-test=stale-info]").text()).toContain("Newer analyses since this version: 3.");
    expect(wrapper.find("[data-test=meta]").text()).toContain("Ada");
    const versions = wrapper.findAll("[data-test^=version-]");
    expect(versions).toHaveLength(2);
    expect(versions[0]!.text()).toContain("current");
  });

  it("opens a version as a diff against the previous one, or rendered", async () => {
    mockApi(replies);
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    await wrapper.find("[data-test=version-v2] button").trigger("click");
    await flushPromises();
    const kinds = wrapper.findAll("[data-test=diff] [data-kind]").map((l) => [l.attributes("data-kind"), l.text()]);
    expect(kinds).toEqual([
      ["same", "line 1"],
      ["del", "- line 2"],
      ["add", "+ line 3"],
    ]);
    await wrapper.find("[data-test=show-rendered]").trigger("click");
    expect(wrapper.find("[data-test=version] [data-test=diff]").exists()).toBe(false);
    expect(wrapper.find("[data-test=version]").text()).toContain("line 1");
  });

  it("diffs the first version against nothing", async () => {
    mockApi(replies);
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    expect(wrapper.findAll("[data-test=diff] [data-kind=add]")).toHaveLength(2);
    expect(wrapper.text()).toContain("The first version: everything is new.");
  });

  it("diffs the last loaded version against its unloaded predecessor and loads more", async () => {
    const fn = mockApi({
      ...replies,
      [`GET ${base}/versions?offset=0&limit=200`]: { body: { items: [version("v2", true), version("v1")], total: 3 } },
      [`GET ${base}/versions?offset=2&limit=1`]: { body: { items: [version("v0")], total: 3 } },
      [`GET ${base}/versions?offset=2&limit=200`]: { body: { items: [version("v0")], total: 3 } },
      [`GET ${base}/versions/v0`]: { body: { ...version("v0"), body: "line 1\n" } },
    });
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain(`GET ${base}/versions/v0`);
    expect(wrapper.text()).toContain("Changes against the previous version.");
    expect(wrapper.findAll("[data-test=diff] [data-kind=add]")).toHaveLength(1);

    await wrapper.find("[data-test=more-versions]").trigger("click");
    await flushPromises();
    expect(wrapper.findAll("[data-test^=version-]")).toHaveLength(3);
    expect(wrapper.find("[data-test=more-versions]").exists()).toBe(false);
  });

  it("drops the version list and selection of the previous page", async () => {
    mockApi({
      ...replies,
      "GET /api/topics/t/overview/q": { body: pageView("t", "q") },
      "GET /api/topics/t/overview/q/versions": { body: page([version("q1", true)]) },
    });
    const { wrapper, router } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    await wrapper.find("[data-test=version-v2] button").trigger("click");
    await flushPromises();
    await router.push("/topics/t/overview/q");
    await flushPromises();
    expect(wrapper.findAll("[data-test^=version-]").map((v) => v.attributes("data-test"))).toEqual(["version-q1"]);
    expect(wrapper.find("[data-test=version]").exists()).toBe(false);
  });

  it("shows a topic's review under its own route", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t/review": { body: pageView("t", null, { body: "The review." }) },
      "GET /api/topics/t/review/versions": { body: page([version("r1", true)]) },
    });
    const { wrapper } = await mountApp("/topics/t/review", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Review: T");
    expect(wrapper.find("[data-test=body]").text()).toBe("The review.");
    expect(wrapper.findAll("[data-test^=version-]")).toHaveLength(1);
  });

  it("shows not-found for a review never written", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/topics/t/review", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
