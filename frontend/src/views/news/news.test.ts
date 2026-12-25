import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { feed, newsSummary, newsView, page, topic } from "@/test/content";

const LIST = "GET /api/news?offset=0&limit=50";

describe("news list", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists news with the total", async () => {
    mockApi({ [LIST]: { body: { items: [newsSummary("n1"), newsSummary("n2")], total: 2 } } });
    const { wrapper } = await mountApp("/news", spaceCtx("viewer"));
    expect(wrapper.findAll("[data-test^=news-n]")).toHaveLength(2);
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 2");
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);
  });

  it("sends the URL's filters to the API and shows them in the filter bar", async () => {
    const fn = mockApi({ "GET /api/feeds": { body: page([feed("f1")]) } });
    const { wrapper } = await mountApp("/news?status=new&feed=f1&domain=x.cz&q=chip&nope=1", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/news?status=new&feed=f1&domain=x.cz&q=chip&offset=0&limit=50");
    expect((wrapper.find("[data-test=filter-status]").element as HTMLSelectElement).value).toBe("new");
    expect((wrapper.find("[data-test=filter-feed]").element as HTMLSelectElement).value).toBe("f1");
    expect((wrapper.find("[data-test=filter-q]").element as HTMLInputElement).value).toBe("chip");
  });

  it("puts a changed filter into the URL and reloads", async () => {
    const fn = mockApi({ "GET /api/topics": { body: page([topic("chips")]) } });
    const { wrapper, router } = await mountApp("/news", spaceCtx("viewer"));
    await wrapper.find("[data-test=filter-topic]").setValue("chips");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({ topic: "chips", sort: "published_desc" });
    expect(calls(fn)).toContain("GET /api/news?topic=chips&sort=published_desc&offset=0&limit=50");
    await wrapper.find("[data-test=filter-domain]").setValue("y.cz");
    await wrapper.find("[data-test=filters]").trigger("submit");
    await flushPromises();
    expect(router.currentRoute.value.query).toMatchObject({ topic: "chips", domain: "y.cz" });
    await wrapper.find("[data-test=clear]").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({});
  });

  it("loads more from the next offset", async () => {
    const first = Array.from({ length: 50 }, (_, i) => newsSummary(`a${i}`));
    mockApi({
      [LIST]: { body: { items: first, total: 51 } },
      "GET /api/news?offset=50&limit=50": { body: { items: [newsSummary("last")], total: 51 } },
    });
    const { wrapper } = await mountApp("/news", spaceCtx("viewer"));
    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(wrapper.findAll("article")).toHaveLength(51);
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);
  });

  it("shows an API error", async () => {
    mockApi({ "GET /api/news?tag=gone&offset=0&limit=50": { status: 422, body: { code: "validation", fields: { tag: "unknown" } } } });
    const { wrapper } = await mountApp("/news?tag=gone", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=error]").text()).toBe("Unknown tag.");
  });
});

describe("news item", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("shows the item with its article, links and filters by its domain and feed", async () => {
    mockApi({
      "GET /api/news/n1": {
        body: newsView("n1", {
          feed_id: "f1",
          summary: "See [the analysis](/analyses/a).",
          analyses: ["a"],
          backlinks: [{ kind: "analysis", key: "a", title: "A" }],
          backlinks_total: 1,
        }),
      },
      "GET /api/feeds": { body: page([feed("f1")]) },
    });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("News n1");
    expect(wrapper.find("[data-test=article] strong").text()).toBe("article");
    expect(wrapper.find("[data-test=by-domain]").attributes("href")).toBe("/news?domain=x.cz");
    expect(wrapper.find("[data-test=by-feed]").attributes("href")).toBe("/news?feed=f1");
    expect(wrapper.find("[data-test=analyses] a").attributes("href")).toBe("/analyses/a");
    expect(wrapper.find("[data-test=backlinks]").exists()).toBe(true);
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
  });

  it("links a PDF article to its attachment and the original, showing its figures", async () => {
    const att = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    const figure = `/api/attachments/${att}/figures/${"ab".repeat(32)}`;
    mockApi({
      "GET /api/news/n1": {
        body: newsView("n1", { article_source: "pdf", article_attachment: att, article_markdown: `Text ![f](${figure})` }),
      },
    });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=pdf-attachment]").attributes("href")).toBe(`/attachments/${att}`);
    // The PDF itself is not kept (#13): no download.
    expect(wrapper.find("[data-test=pdf-download]").exists()).toBe(false);
    expect(wrapper.find("[data-test=article] img").attributes("src")).toBe(figure);
  });

  it("shows no PDF links for an HTML article", async () => {
    mockApi({ "GET /api/news/n1": { body: newsView("n1") } });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=pdf-article]").exists()).toBe(false);
  });

  it("shows not-found for an unknown item", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/news/gone", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });

  it("polls a pending article every 3 s until it is there", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    let status: "pending" | "ok" = "pending";
    const fn = mockApi({ "GET /api/news/n1": () => ({ body: newsView("n1", { article_status: status, article_markdown: null }) }) });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    const reads = () => pageCalls(fn).filter((c) => c === "GET /api/news/n1").length;
    expect(wrapper.find("[data-test=polling]").exists()).toBe(true);
    await vi.advanceTimersByTimeAsync(3000);
    expect(reads()).toBe(2);
    status = "ok";
    await vi.advanceTimersByTimeAsync(3000);
    await flushPromises();
    expect(reads()).toBe(3);
    expect(wrapper.find("[data-test=article-status]").text()).toBe("article");
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(reads()).toBe(3);
  });

  it("gives up after 2 minutes and offers a refresh, which polls again", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const fn = mockApi({ "GET /api/news/n1": { body: newsView("n1", { article_status: "pending", article_markdown: null }) } });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    const reads = () => pageCalls(fn).filter((c) => c === "GET /api/news/n1").length;
    expect(wrapper.find("[data-test=refresh]").exists()).toBe(false);
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    await flushPromises();
    expect(reads()).toBe(41);
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
    await wrapper.find("[data-test=refresh]").trigger("click");
    await flushPromises();
    expect(reads()).toBe(42);
    expect(wrapper.find("[data-test=polling]").exists()).toBe(true);
  });

  it("shows a skipped article as final: its label and why, no polling", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const fn = mockApi({ "GET /api/news/n1": { body: newsView("n1", { status: "ignored", article_status: "skipped", article_markdown: null }) } });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=article-status]").text()).toBe("article skipped");
    expect(wrapper.find("[data-test=skipped]").text()).toContain("not fetched while the item is ignored");
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(calls(fn).filter((c) => c === "GET /api/news/n1")).toHaveLength(1);
  });

  it("stops polling when leaving the item", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const fn = mockApi({ "GET /api/news/n1": { body: newsView("n1", { article_status: "pending" }) } });
    const { router } = await mountApp("/news/n1", spaceCtx("viewer"));
    await router.push("/search");
    await flushPromises();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(calls(fn).filter((c) => c === "GET /api/news/n1")).toHaveLength(1);
  });
});
