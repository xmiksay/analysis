import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { SharedNewsItem, SharedTopics } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";

const AT = "2026-12-24T12:00:00Z";
const ID = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
const PUB = { slug: "pub", name: "Pub Lab" };
const TREE: SharedTopics = {
  space: PUB,
  items: [
    { slug: "energy", parent: null, title: "Energy", position: 0 },
    { slug: "gas", parent: "energy", title: "Gas", position: 0 },
  ],
};
const ITEM: SharedNewsItem = {
  id: ID,
  title: "Gas prices jump",
  url: "https://news.example/gas",
  domain: "news.example",
  published_at: AT,
  created_at: AT,
  summary: "Read [the take](/@pub/analyses/gas-take).",
  status: "analyzed",
  topics: [{ slug: "gas", title: "Gas" }],
  analyses: [{ slug: "gas-take", title: "Gas take" }],
  cross_links: [],
};
const base = { "GET /api/shared/pub/topics": { body: TREE } };
const LIST = "GET /api/shared/pub/news?offset=0&limit=50";
const PROBE = "GET /api/shared/pub/news?limit=1";
const page = (items: SharedNewsItem[], total = items.length) => ({ body: { items, total } });

describe("a followed space's shared news", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the items: the original in a new tab, reader links to topics and analyses", async () => {
    mockApi({ ...base, [PROBE]: page([ITEM]), [LIST]: page([ITEM]) });
    const { wrapper } = await mountApp("/@pub/news", spaceCtx("viewer"));
    const row = wrapper.find(`[data-test=news-${ID}]`);
    const title = row.find("[data-test=title]");
    expect(title.attributes("href")).toBe("https://news.example/gas");
    expect(title.attributes("target")).toBe("_blank");
    expect(title.attributes("rel")).toContain("noopener noreferrer");
    expect(row.find("[data-test=domain]").text()).toBe("news.example");
    expect(row.text()).toContain("analyzed");
    expect(row.find("[data-test=topics] a").attributes("href")).toBe("/@pub/topics/gas");
    expect(row.find("[data-test=analyses] a").attributes("href")).toBe("/@pub/analyses/gas-take");
    expect(row.find(".markdown a").attributes("href")).toBe("/@pub/analyses/gas-take");
    expect(wrapper.find("[data-test=total]").text()).toContain("1");
  });

  it("filters by the publisher's topic and a text, and pages", async () => {
    const more = { ...ITEM, id: "7f9619ff-8b86-d011-b42d-00c04fc964ff", title: "Older" };
    const fn = mockApi({
      ...base,
      "GET /api/shared/pub/news?topic=energy&q=lng&offset=0&limit=50": page([ITEM], 2),
      "GET /api/shared/pub/news?topic=energy&q=lng&offset=1&limit=50": page([more], 2),
    });
    const { wrapper } = await mountApp("/@pub/news?topic=energy&q=lng", spaceCtx("viewer"));
    const options = wrapper.findAll("[data-test=filter-topic] option").map((o) => o.attributes("value"));
    expect(options).toEqual(expect.arrayContaining(["energy", "gas"]));
    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("GET /api/shared/pub/news?topic=energy&q=lng&offset=1&limit=50");
    expect(wrapper.findAll("[data-test^=news-]").length).toBe(2);
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);
  });

  it("says news that is not shared is not available, and hides the nav link", async () => {
    mockApi(base);
    const { wrapper } = await mountApp("/@pub/news", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=unavailable]").text()).toContain("does not share its news");
    expect(wrapper.find("[data-test=shared-news-link]").exists()).toBe(false);
  });

  it("links the news from the space's nav only while they are shared", async () => {
    mockApi({ ...base, [PROBE]: page([]) });
    const { wrapper } = await mountApp("/@pub/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=shared-news-link]").attributes("href")).toBe("/@pub/news");
  });
});
