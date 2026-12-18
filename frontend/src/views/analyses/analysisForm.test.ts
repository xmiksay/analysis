import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { analysisView, page, tag, topic } from "@/test/content";
import { arrive, confirmIn, fieldError, setMarkdown, submit } from "@/test/forms";

const TOPICS = page([topic("t"), topic("u")]);
const TAGS = page([tag("x")]);
const NEWS_ID = "0f8fad5b-d9cb-469f-a165-70867728950e";

describe("analysis form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("creates an analysis with every field the write takes", async () => {
    const put = vi.fn(() => ({ status: 201, body: { ...analysisView("chips"), warnings: [] } }));
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "PUT /api/analyses/chips": put,
      "GET /api/analyses/chips": () =>
        put.mock.calls.length ? { body: analysisView("chips") } : { status: 404, body: { code: "not_found" } },
    });
    const { wrapper, router } = await mountApp("/new/analysis?topic=t", spaceCtx("editor"));
    expect(wrapper.find<HTMLInputElement>("[data-test=topic-check-t]").element.checked).toBe(true);

    await wrapper.find("[data-test=field-title] input").setValue("Chips");
    await wrapper.find("[data-test=topic-check-u]").setValue(true);
    await wrapper.find("[data-test=tag-x]").trigger("click");
    await wrapper.find("[data-test=keywords]").setValue("tsmc, Fabs ,");
    await wrapper.find("[data-test=relevance]").setValue("high");
    await wrapper.find("[data-test=impact]").setValue("negative");
    await wrapper.find("[data-test=confidence]").setValue("low");
    await setMarkdown(wrapper, "summary", "Short.");
    await setMarkdown(wrapper, "body", "## Body\n\n- [source](https://x.cz/1)");
    await wrapper.find("[data-test=source-add]").trigger("click");
    await wrapper.find("[data-test=source-0] [data-test=source-url]").setValue("https://x.cz/1");
    await wrapper.find("[data-test=source-0] [data-test=source-date]").setValue("2026-12-01");
    await wrapper.find("[data-test=source-add]").trigger("click");
    await wrapper.find("[data-test=source-1] [data-test=source-url]").setValue("https://y.cz/2");
    await wrapper.find("[data-test=source-1] [data-test=source-title]").setValue("Two");
    await wrapper.find("[data-test=source-1] [data-test=source-up]").trigger("click");
    await wrapper.find("[data-test=news-input]").setValue(`/news/${NEWS_ID}`);
    await wrapper.find("[data-test=news-add]").trigger("click");
    await wrapper.find("[data-test=supersedes]").setValue("old-chips");
    await submit(wrapper, "analysis-form");

    expect(calls(fn)).toContain("GET /api/analyses/chips");
    expect(put).toHaveBeenCalledWith({
      title: "Chips",
      summary: "Short.",
      body: "## Body\n\n- [source](https://x.cz/1)",
      tags: ["x"],
      keywords: ["tsmc", "Fabs"],
      relevance: "high",
      impact: "negative",
      confidence: "low",
      status: "active",
      topics: ["t", "u"],
      sources: [
        { url: "https://y.cz/2", title: "Two", published_at: null },
        { url: "https://x.cz/1", title: null, published_at: "2026-12-01T00:00:00Z" },
      ],
      news: [NEWS_ID],
      supersedes: "old-chips",
    });
    await arrive(router, "/analyses/chips");
  });

  it("refuses an invalid news reference before sending", async () => {
    mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/tags": { body: TAGS } });
    const { wrapper } = await mountApp("/new/analysis", spaceCtx("editor"));
    await wrapper.find("[data-test=news-input]").setValue("/news/42");
    await wrapper.find("[data-test=news-add]").trigger("click");
    expect(wrapper.find("[data-test=news-invalid]").exists()).toBe(true);
    expect(wrapper.find("[data-test=news-editor] li").exists()).toBe(false);
  });

  it("edits only what changed and shows field errors, also inside the sources", async () => {
    const stored = analysisView("a", {
      status: "superseded",
      topics: ["t"],
      keywords: ["k"],
      sources: [{ url: "https://x.cz/1", title: "One", published_at: null, domain: "x.cz", relevance: "normal" }],
      news: [{ id: NEWS_ID, title: "The news", url: "https://x.cz/n" }],
    });
    const put = vi.fn(() => ({ status: 422, body: { code: "validation", fields: { "sources[0].url": "too_long", topics: "required" } } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/analyses/a": { body: stored },
      "PUT /api/analyses/a": put,
    });
    const { wrapper, router } = await mountApp("/analyses/a/edit", spaceCtx("editor"));
    expect(wrapper.find("[data-test=slug]").exists()).toBe(false);
    // The system's status is shown, not offered (an omitted status keeps it).
    expect(wrapper.find("[data-test=status]").exists()).toBe(false);
    expect(wrapper.find("[data-test=status-superseded]").text()).toBe("superseded");
    expect(wrapper.find(`[data-test=news-${NEWS_ID}]`).text()).toContain("The news");

    await wrapper.find("[data-test=topic-check-t]").setValue(false);
    await wrapper.find("[data-test=source-0] [data-test=source-url]").setValue("https://x.cz/" + "a".repeat(10));
    await wrapper.find(`[data-test=news-${NEWS_ID}] [data-test=news-remove]`).trigger("click");
    await submit(wrapper, "analysis-form");

    expect(put).toHaveBeenCalledWith({
      topics: [],
      sources: [{ url: "https://x.cz/aaaaaaaaaa", title: "One", published_at: null }],
      news: [],
    });
    expect(fieldError(wrapper, "topics")).toBe("Pick at least one topic.");
    expect(wrapper.find("[data-test=source-0]").text()).toContain("The value is too long.");
    expect(wrapper.find("[data-test=form-error]").text()).toBe("Check the entered values.");
    expect(router.currentRoute.value.path).toBe("/analyses/a/edit");
  });

  it("retracts an analysis and saves its warnings", async () => {
    const put = vi.fn(() => ({ body: { ...analysisView("a", { status: "retracted" }), warnings: [{ field: "tags", code: "unknown_tag", value: "gone" }] } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/analyses/a": () => ({ body: analysisView("a", { topics: ["t"], status: put.mock.calls.length ? "retracted" : "active" }) }),
      "PUT /api/analyses/a": put,
    });
    const { wrapper, router } = await mountApp("/analyses/a/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=status]").setValue("retracted");
    await submit(wrapper, "analysis-form");
    expect(put).toHaveBeenCalledWith({ status: "retracted" });
    await arrive(router, "/analyses/a");
    expect(wrapper.find("[data-test=status]").text()).toBe("retracted");
    expect(wrapper.find("[data-test=save-notice]").text()).toContain("the unknown tag gone was dropped");
  });

  it("treats keyword spacing as no change: not dirty, nothing sent", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/analyses/a": { body: analysisView("a", { topics: ["t"], keywords: ["a", "b"] }) },
    });
    const { wrapper, router } = await mountApp("/analyses/a/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=keywords]").setValue("a,b");
    expect(wrapper.find("[data-test=dirty]").exists()).toBe(false);
    await submit(wrapper, "analysis-form");
    await arrive(router, "/analyses/a");
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual([]);
  });

  it("ignores a stale load when another analysis was opened meanwhile", async () => {
    let release = () => {};
    const gate = new Promise<void>((resolve) => (release = resolve));
    const api = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/analyses/a": { body: analysisView("a", { title: "A" }) },
      "GET /api/analyses/b": { body: analysisView("b", { title: "B" }) },
    });
    // The first analysis answers only after the second one is open and edited.
    vi.stubGlobal("fetch", (url: string, init?: RequestInit) =>
      url === "/api/analyses/a" ? gate.then(() => api(url, init)) : api(url, init),
    );
    const { wrapper, router } = await mountApp("/analyses/a/edit", spaceCtx("editor"));
    await router.push("/analyses/b/edit");
    await flushPromises();
    await wrapper.find("[data-test=field-title] input").setValue("B edited");
    release();
    await flushPromises();
    expect(wrapper.find<HTMLInputElement>("[data-test=field-title] input").element.value).toBe("B edited");
    expect(wrapper.find("[data-test=error]").exists()).toBe(false);
  });

  it("deletes an analysis after confirming", async () => {
    const fn = mockApi({
      "GET /api/analyses/a": { body: analysisView("a") },
      "DELETE /api/analyses/a": { status: 204 },
      "GET /api/analyses": { body: page([]) },
    });
    const { wrapper, router } = await mountApp("/analyses/a", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=delete]");
    expect(calls(fn)).toContain("DELETE /api/analyses/a");
    await arrive(router, "/analyses");
  });
});
