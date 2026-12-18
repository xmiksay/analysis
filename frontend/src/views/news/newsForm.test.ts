import { afterEach, describe, expect, it, vi } from "vitest";
import { mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { newsView, page, tag } from "@/test/content";
import { arrive, fieldError, setMarkdown, submit } from "@/test/forms";

const sent = (fn: ReturnType<typeof mockApi>) =>
  JSON.parse(String(fn.mock.calls.find(([url, init]) => url === "/api/news" && init?.method === "PUT")?.[1]?.body)) as unknown;

describe("manual news form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is the editors': a viewer cannot open it", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/new/news", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });

  it("creates an item by URL and shows the save warnings on it", async () => {
    const fn = mockApi({
      "GET /api/tags": { body: page([tag("x")]) },
      "PUT /api/news": {
        status: 201,
        body: { ...newsView("n9"), warnings: [{ field: "article_markdown", code: "link_unknown", value: "/topics/gone" }] },
      },
      "GET /api/news/n9": { body: newsView("n9") },
    });
    const { wrapper, router } = await mountApp("/new/news", spaceCtx("editor"));
    await wrapper.find("[data-test=url]").setValue("https://x.cz/n9");
    await wrapper.find("[data-test=news-form] [data-test=title]").setValue("Manual");
    await wrapper.find("[data-test=tag-x]").trigger("click");
    await setMarkdown(wrapper, "article_markdown", "See [it](/topics/gone).");
    await submit(wrapper, "news-form");
    await arrive(router, "/news/n9");
    expect(sent(fn)).toEqual({ url: "https://x.cz/n9", title: "Manual", article_markdown: "See [it](/topics/gone).", tags: ["x"] });
    expect(wrapper.find("[data-test=warning]").text()).toBe("Article: the link /topics/gone points to no record (yet).");
  });

  it("tells when the URL was already stored (a create answered 200)", async () => {
    mockApi({ "PUT /api/news": { status: 200, body: { ...newsView("n1"), warnings: [] } }, "GET /api/news/n1": { body: newsView("n1") } });
    const { wrapper, router } = await mountApp("/new/news", spaceCtx("editor"));
    await wrapper.find("[data-test=url]").setValue("https://www.x.cz/n1");
    await wrapper.find("[data-test=news-form] [data-test=title]").setValue("Again");
    await submit(wrapper, "news-form");
    await arrive(router, "/news/n1");
    expect(wrapper.find("[data-test=notice-existed]").exists()).toBe(true);
  });

  it("edits only the changed fields, keyed by the stored URL", async () => {
    const fn = mockApi({
      "GET /api/news/n1": { body: newsView("n1") },
      "PUT /api/news": { body: { ...newsView("n1", { title: "Renamed" }), warnings: [] } },
    });
    const { wrapper, router } = await mountApp("/news/n1/edit", spaceCtx("editor"));
    expect(wrapper.find("input[data-test=url]").exists()).toBe(false);
    await wrapper.find("[data-test=news-form] [data-test=title]").setValue("Renamed");
    await submit(wrapper, "news-form");
    await arrive(router, "/news/n1");
    expect(sent(fn)).toEqual({ url: "https://x.cz/n1", title: "Renamed" });
    expect(wrapper.find("[data-test=save-notice]").exists()).toBe(false);
  });

  it("shows field errors", async () => {
    mockApi({ "PUT /api/news": { status: 422, body: { code: "validation", fields: { url: "not_allowed", title: "required" } } } });
    const { wrapper } = await mountApp("/new/news", spaceCtx("editor"));
    await wrapper.find("[data-test=url]").setValue("http://10.0.0.1/a");
    await submit(wrapper, "news-form");
    expect(fieldError(wrapper, "url")).toContain("This address is not allowed");
    expect(fieldError(wrapper, "title")).toBe("Enter a title.");
  });
});
