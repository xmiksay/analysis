import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { SharedAnalysis, SharedPage, SharedTopicDetail, SharedTopics } from "@/api/types";
import { clearRenderCache } from "@/markdown/blocks";
import { calls, mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";

const AT = "2026-12-03T12:00:00Z";
const PUB = { slug: "pub", name: "Pub Lab" };
const SHA = "b".repeat(64);
const ID = "6f9619ff-8b86-d011-b42d-00c04fc964ff";

const TREE: SharedTopics = {
  space: PUB,
  items: [
    { slug: "energy", parent: null, title: "Energy", position: 0 },
    { slug: "gas", parent: "energy", title: "Gas", position: 0 },
  ],
};

const TOPIC: SharedTopicDetail = {
  space: PUB,
  topic: TREE.items[0]!,
  description: `Intro ![fig](/api/shared/pub/figures/${ID}/${SHA}) and [gone](/@other/analyses/x)`,
  children: ["gas"],
  pages: [
    {
      slug: "outlook",
      title: "Outlook",
      summary: "Short, [lost](/@other/topics/z)",
      position: 0,
      updated_at: AT,
      cross_links: [{ path: "/@other/topics/z", space: "other", kind: "topic", key: "z", available: false }],
    },
  ],
  cross_links: [{ path: "/@other/analyses/x", space: "other", kind: "analysis", key: "x", available: false }],
  updated_at: AT,
};

const PAGE: SharedPage = {
  space: PUB,
  topic: "energy",
  topic_title: "Energy",
  slug: "outlook",
  title: "Outlook",
  position: 0,
  summary: "",
  body: "Prices\n\n```chart\nseries: gas\n```\n",
  cross_links: [],
  updated_at: AT,
};

const ANALYSIS: SharedAnalysis = {
  space: PUB,
  slug: "old",
  title: "Old take",
  summary: "Sum",
  body: "Body [next](/@pub/analyses/new)",
  status: "superseded",
  supersedes: null,
  superseded_by: ["new"],
  relevance: "high",
  impact: "negative",
  confidence: "medium",
  keywords: ["lng"],
  topics: ["energy"],
  sources: [{ url: "https://src.example/a", domain: "src.example", title: "Src", published_at: null }],
  news: [{ title: "Wire", url: "https://news.example/n" }],
  cross_links: [],
  created_at: AT,
  updated_at: AT,
};

const base = { "GET /api/shared/pub/topics": { body: TREE } };

describe("reader views of a followed space", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  it("labels the space, lists its topic tree and leads back", async () => {
    mockApi(base);
    const { wrapper } = await mountApp("/@pub/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=shared-label]").text()).toBe("Pub Lab · shared");
    expect(wrapper.find("[data-test=shared-back]").attributes("href")).toBe("/");
    const links = wrapper.findAll("[data-test=shared-topics] a");
    expect(links.map((a) => [a.text(), a.attributes("href")])).toEqual([
      ["Energy", "/@pub/topics/energy"],
      ["Gas", "/@pub/topics/gas"],
    ]);
  });

  it("says a space that is not followed is not available", async () => {
    const fn = mockApi({ "GET /api/shared/nope/topics": { status: 404, body: { code: "not_found" } } });
    const { wrapper } = await mountApp("/@nope/topics/x", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=unavailable]").text()).toContain("not followed");
    expect(pageCalls(fn)).toEqual(["GET /api/shared/nope/topics"]);
  });

  it("shows a topic read-only: its figures, an unavailable cross link as text, no edit actions", async () => {
    mockApi({ ...base, "GET /api/shared/pub/topics/energy": { body: TOPIC } });
    const { wrapper } = await mountApp("/@pub/topics/energy", spaceCtx("owner"));
    const desc = wrapper.find("[data-test=description]");
    expect(desc.find("img").attributes("src")).toBe(`/api/shared/pub/figures/${ID}/${SHA}`);
    expect(desc.find("[data-test=unavailable]").text()).toMatch(/^gone \(Unavailable/);
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
    expect(wrapper.find("[data-test=children] a").attributes("href")).toBe("/@pub/topics/gas");
    expect(wrapper.find("[data-test=page-outlook] a").attributes("href")).toBe("/@pub/topics/energy/overview/outlook");
    // A page summary's own cross links mute its unavailable ones.
    expect(wrapper.find("[data-test=page-outlook] [data-test=unavailable]").text()).toMatch(/^lost/);
    expect(wrapper.find("[data-test=topic-analyses]").attributes("href")).toBe("/@pub/analyses?topic=energy");
  });

  it("draws an overview page's charts with the publisher's series", async () => {
    const fn = mockApi({
      ...base,
      "GET /api/shared/pub/topics/energy/overview/outlook": { body: PAGE },
      "POST /api/render?space=pub": { text: '<svg xmlns="http://www.w3.org/2000/svg"><title>Gas</title></svg>' },
    });
    const { wrapper } = await mountApp("/@pub/topics/energy/overview/outlook", spaceCtx("viewer"));
    await flushPromises();
    expect(calls(fn)).toContain("POST /api/render?space=pub");
    expect(wrapper.find("[data-test=topic]").attributes("href")).toBe("/@pub/topics/energy");
    expect(wrapper.find("[data-render=chart]").attributes("data-render-status")).toBe("ok");
  });

  it("marks a superseded analysis and links its successors in the space", async () => {
    mockApi({ ...base, "GET /api/shared/pub/analyses/old": { body: ANALYSIS } });
    const { wrapper } = await mountApp("/@pub/analyses/old", spaceCtx("viewer"));
    const banner = wrapper.find("[data-test=superseded-banner]");
    expect(banner.text()).toContain("This analysis has been superseded.");
    expect(banner.find("a").attributes("href")).toBe("/@pub/analyses/new");
    expect(wrapper.find("[data-test=topics] a").text()).toBe("Energy");
    expect(wrapper.find("[data-test=body] a").attributes("href")).toBe("/@pub/analyses/new");
    expect(wrapper.find("[data-test=sources] a").attributes("href")).toBe("https://src.example/a");
    expect(wrapper.find("[data-test=news] a").attributes("href")).toBe("https://news.example/n");
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
  });

  it("says a record that is not shared is not available", async () => {
    mockApi({ ...base, "GET /api/shared/pub/analyses/gone": { status: 404, body: { code: "not_found" } } });
    const { wrapper } = await mountApp("/@pub/analyses/gone", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=unavailable]").text()).toContain("not shared");
    expect(wrapper.find("[data-test=shared-label]").exists()).toBe(true);
  });

  it("lists analyses filtered by the publisher's topics", async () => {
    const item = {
      ...ANALYSIS,
      status: "active" as const,
      summary: "See [z](/@other/analyses/z).",
      cross_links: [{ path: "/@other/analyses/z", space: "other", kind: "analysis" as const, key: "z", available: false }],
    };
    const fn = mockApi({
      ...base,
      "GET /api/shared/pub/analyses?topic=gas&offset=0&limit=50": { body: { items: [item], total: 1 } },
    });
    const { wrapper } = await mountApp("/@pub/analyses?topic=gas", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/shared/pub/analyses?topic=gas&offset=0&limit=50");
    expect(wrapper.find("[data-test=filter-topic]").findAll("option").map((o) => o.text().trim())).toEqual(["any", "Energy", "Gas"]);
    expect(wrapper.find("[data-test=analysis-old] a").attributes("href")).toBe("/@pub/analyses/old");
    expect(wrapper.find("[data-test=analysis-old] [data-test=unavailable]").text()).toMatch(/^z/);
  });

  it("reads a link into the own space through the own routes", async () => {
    mockApi({});
    const { router } = await mountApp("/@Acme/topics/t", spaceCtx("viewer"));
    expect(router.currentRoute.value.fullPath).toBe("/topics/t");
  });
});
