import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, pageView, tag, topic, topicDetail } from "@/test/content";
import { arrive, setMarkdown, submit } from "@/test/forms";

// The edit forms' save / leave flow: no-op saves, the unsaved guard, merged creates, reorder failures.

const T = topic("t", { description: "Old **text**" });
const TOPICS = page([T, topic("u"), topic("v")]);
const TAGS = page([tag("x")]);

function stubConfirm(answer: boolean) {
  const confirm = vi.fn(() => answer);
  vi.stubGlobal("confirm", confirm);
  return confirm;
}

describe("edit form flow", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("opens in WYSIWYG without marking the form changed", async () => {
    mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/tags": { body: TAGS }, "GET /api/topics/t": { body: topicDetail("t", { topic: T }) } });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await vi.waitFor(() => expect(wrapper.find("[data-test=field-description] .ProseMirror strong").text()).toBe("text"));
    expect(wrapper.find("[data-test=dirty]").exists()).toBe(false);
    const confirm = stubConfirm(false);
    await router.push("/search");
    expect(confirm).not.toHaveBeenCalled();
    expect(router.currentRoute.value.path).toBe("/search");
  });

  it("saves nothing when nothing changed, and just goes back", async () => {
    const fn = mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/tags": { body: TAGS }, "GET /api/topics/t": { body: topicDetail("t", { topic: T }) } });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await submit(wrapper, "topic-form");
    await arrive(router, "/topics/t");
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual([]);
  });

  it("does not ask after a successful save", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "PUT /api/topics/t": { body: { ...topic("t"), warnings: [] } },
    });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("Renamed");
    const confirm = stubConfirm(false);
    await submit(wrapper, "topic-form");
    await arrive(router, "/topics/t");
    expect(confirm).not.toHaveBeenCalled();
  });

  it("says so when a create merged into a record made meanwhile (200, not 201)", async () => {
    const put = vi.fn(() => ({ status: 200, body: { ...topic("n"), warnings: [] } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "PUT /api/topics/n": put,
      "GET /api/topics/n": () => (put.mock.calls.length ? { body: topicDetail("n") } : { status: 404, body: { code: "not_found" } }),
    });
    const { wrapper, router } = await mountApp("/new/topic", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("N");
    await submit(wrapper, "topic-form");
    await arrive(router, "/topics/n");
    expect(wrapper.find("[data-test=notice-existed]").text()).toContain("already existed");
  });

  it("guards the page form when it switches to the review form and on", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t/overview/p": { body: pageView("t", "p") },
      "GET /api/topics/t/review": { body: pageView("t", null) },
    });
    const { wrapper, router } = await mountApp("/topics/t/overview/p/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("Changed");
    const confirm = stubConfirm(false);
    await router.push("/topics/t/review/edit");
    expect(confirm).toHaveBeenCalledOnce();
    expect(router.currentRoute.value.path).toBe("/topics/t/overview/p/edit");

    confirm.mockReturnValue(true);
    await router.push("/topics/t/review/edit");
    await flushPromises();
    expect(wrapper.find("[data-test=field-title]").exists()).toBe(false);
    await setMarkdown(wrapper, "summary", "New summary");
    confirm.mockReturnValue(false);
    confirm.mockClear();
    await router.push("/search");
    expect(confirm).toHaveBeenCalledOnce();
    expect(router.currentRoute.value.path).toBe("/topics/t/review/edit");
  });
});

describe("reorder after a failed write", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reloads the tree once when a topic move fails half-way", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/v": { body: topicDetail("v") },
      "PUT /api/topics/v": { body: { ...topic("v"), warnings: [] } },
      "PUT /api/topics/u": { status: 500, body: { code: "internal" } },
    });
    const { wrapper } = await mountApp("/topics/v", spaceCtx("editor"));
    const before = calls(fn).filter((c) => c === "GET /api/topics").length;
    await wrapper.find("[data-test=move-up]").trigger("click");
    await flushPromises();
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual(["PUT /api/topics/v", "PUT /api/topics/u"]);
    // One reload, after the last write (not one per write).
    expect(calls(fn).filter((c) => c === "GET /api/topics")).toHaveLength(before + 1);
    expect(calls(fn).lastIndexOf("GET /api/topics")).toBeGreaterThan(calls(fn).indexOf("PUT /api/topics/u"));
    expect(wrapper.find("[data-test=action-error]").exists()).toBe(true);
  });

  it("reloads the topic's pages when a page move fails half-way", async () => {
    const summary = (slug: string) => ({
      slug, title: slug, summary: "", position: 0, tags: [], updated_at: "2026-12-01T10:00:00Z", stale: false, newer_analyses: 0,
    });
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t": { body: topicDetail("t", { pages: [summary("p"), summary("q"), summary("r")] }) },
      "PUT /api/topics/t/overview/r": { body: { ...pageView("t", "r"), warnings: [] } },
      "PUT /api/topics/t/overview/q": { status: 500, body: { code: "internal" } },
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("editor"));
    const before = calls(fn).filter((c) => c === "GET /api/topics/t").length;
    await wrapper.find("[data-test=order-r] [data-test=page-up]").trigger("click");
    await flushPromises();
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual(["PUT /api/topics/t/overview/r", "PUT /api/topics/t/overview/q"]);
    expect(calls(fn).filter((c) => c === "GET /api/topics/t")).toHaveLength(before + 1);
    expect(wrapper.find("[data-test=order-r] [role=alert]").exists()).toBe(true);
  });
});
