import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import type { NewsSummary } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx, type Reply } from "@/test/helpers";
import { newsSummary, newsView, page, tag, topic } from "@/test/content";
import { arrive, confirmIn } from "@/test/forms";

const LIST = "GET /api/news?offset=0&limit=50";
const TREE = { "GET /api/topics": { body: page([topic("a"), topic("b")]) }, "GET /api/tags": { body: page([tag("x")]) } };

/** A triage answer: the item as the server's status rules make it from the body. */
function triaged(item: NewsSummary, body: { topics?: string[]; status?: string }): Reply {
  const { tags: _, ...rest } = item;
  const topics = body.topics ?? item.topics;
  let status = item.status;
  if (body.status === "ignored") status = "ignored";
  else if (body.status === "new") status = topics.length ? "triaged" : "new";
  else if (body.topics?.length && status === "new") status = "triaged";
  return { body: { ...newsView(item.id, { ...rest, topics, status }), warnings: [] } };
}

const sentBodies = (fn: ReturnType<typeof mockApi>) =>
  Object.fromEntries(
    fn.mock.calls.filter(([, init]) => init?.method === "PUT").map(([url, init]) => [url, JSON.parse(String(init?.body))]),
  );

const rowText = (wrapper: VueWrapper, id: string) => wrapper.find(`[data-test=row-${id}]`).text();

describe("news triage in the list", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("gives a viewer no triage, selection or new-item actions", async () => {
    mockApi({ [LIST]: { body: page([newsSummary("n1")]) } });
    const { wrapper } = await mountApp("/news", spaceCtx("viewer"));
    for (const sel of ["bulk", "select", "triage", "new-news"]) expect(wrapper.find(`[data-test=${sel}]`).exists(), sel).toBe(false);
  });

  it("triages one item inline in one write of what changed, updating its row in place", async () => {
    const n1 = newsSummary("n1", { topics: ["a"] });
    const fn = mockApi({
      ...TREE,
      [LIST]: { body: page([n1, newsSummary("n2")]) },
      "PUT /api/news/n1/topics": (body) => triaged(n1, body as object),
    });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=row-n1] [data-test=triage]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=triage-form] [data-test=topic-check-b]").setValue(true);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { topics: ["a", "b"] } });
    expect(wrapper.find("[data-test=triage-form]").exists()).toBe(false);
    expect(rowText(wrapper, "n1")).toContain("triaged");
    expect(calls(fn).filter((c) => c === LIST)).toHaveLength(1);
  });

  it("ignores and restores through the toggle; an untouched form sends nothing", async () => {
    const n1 = newsSummary("n1", { status: "ignored" });
    const fn = mockApi({ ...TREE, [LIST]: { body: page([n1]) }, "PUT /api/news/n1/topics": (body) => triaged(n1, body as object) });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=triage]").trigger("click");
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({});
    await wrapper.find("[data-test=triage]").trigger("click");
    await wrapper.find("[data-test=triage-ignored]").setValue(false);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { status: "new" } });
    expect(rowText(wrapper, "n1")).not.toContain("ignored");
  });

  it("shows a refused triage in the form", async () => {
    mockApi({ ...TREE, [LIST]: { body: page([newsSummary("n1")]) }, "PUT /api/news/n1/topics": { status: 409, body: { code: "news_analyzed" } } });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=triage]").trigger("click");
    await wrapper.find("[data-test=triage-ignored]").setValue(true);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=triage-error]").text()).toBe("An analyzed item cannot be ignored.");
  });
});

describe("bulk triage", () => {
  afterEach(() => vi.unstubAllGlobals());

  const n1 = newsSummary("n1", { topics: ["a"] });
  const n2 = newsSummary("n2");
  const n3 = newsSummary("n3", { topics: ["b"], status: "triaged" });

  it("adds topics to every selected item, merged with its own; unchanged items get no request", async () => {
    const fn = mockApi({
      ...TREE,
      [LIST]: { body: page([n1, n2, n3]) },
      "PUT /api/news/n1/topics": (body) => triaged(n1, body as object),
      "PUT /api/news/n2/topics": (body) => triaged(n2, body as object),
    });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=select-all]").setValue(true);
    expect(wrapper.find("[data-test=selected]").text()).toBe("Selected: 3");
    await wrapper.find("[data-test=bulk-topics] [data-test=topic-check-b]").setValue(true);
    await wrapper.find("[data-test=bulk-add-topics]").trigger("click");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({
      "/api/news/n1/topics": { topics: ["a", "b"] },
      "/api/news/n2/topics": { topics: ["b"] },
    });
    expect(wrapper.find("[data-test=bulk-summary]").text()).toContain("Changed: 2, unchanged: 1, failed: 0.");
    expect(rowText(wrapper, "n2")).toContain("triaged");
    expect(wrapper.find("[data-test=selected]").text()).toBe("Selected: 0");
  });

  it("reports each refused item with its reason and keeps it selected", async () => {
    const analyzed = newsSummary("n2", { status: "analyzed" });
    mockApi({
      ...TREE,
      [LIST]: { body: page([n1, analyzed]) },
      "PUT /api/news/n1/topics": (body) => triaged(n1, body as object),
      "PUT /api/news/n2/topics": { status: 409, body: { code: "news_analyzed" } },
    });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    for (const row of wrapper.findAll("[data-test=select]")) await row.setValue(true);
    await wrapper.find("[data-test=bulk-ignore]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=bulk-summary]").text()).toContain("Changed: 1, unchanged: 0, failed: 1.");
    expect(wrapper.findAll("[data-test=bulk-failure]").map((f) => f.text())).toEqual(["News n2: An analyzed item cannot be ignored."]);
    expect(rowText(wrapper, "n1")).toContain("ignored");
    expect(wrapper.find("[data-test=selected]").text()).toBe("Selected: 1");
    expect((wrapper.find("[data-test=row-n2] [data-test=select]").element as HTMLInputElement).checked).toBe(true);
  });

  it("restores only the ignored items and keeps the loaded pages", async () => {
    const first = Array.from({ length: 50 }, (_, i) => newsSummary(`a${i}`, { status: "ignored" }));
    const fn = mockApi({
      ...TREE,
      [LIST]: { body: { items: first, total: 51 } },
      "GET /api/news?offset=50&limit=50": { body: { items: [newsSummary("last")], total: 51 } },
      "PUT /api/news/a0/topics": (body) => triaged(first[0]!, body as object),
    });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=row-a0] [data-test=select]").setValue(true);
    await wrapper.find("[data-test=row-last] [data-test=select]").setValue(true);
    await wrapper.find("[data-test=bulk-restore]").trigger("click");
    await flushPromises();
    expect(Object.keys(sentBodies(fn))).toEqual(["/api/news/a0/topics"]);
    expect(wrapper.findAll("[data-test^=row-]")).toHaveLength(51);
    expect(wrapper.find("[data-test=bulk-summary]").text()).toContain("Changed: 1, unchanged: 1, failed: 0.");
  });
});

describe("triage against changes made meanwhile", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("diffs an open form against the item as it opened: a change made meanwhile is not sent back", async () => {
    const n1 = newsSummary("n1", { topics: ["a"] });
    const fn = mockApi({ ...TREE, [LIST]: { body: page([n1]) }, "PUT /api/news/n1/topics": (body) => triaged(n1, body as object) });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=row-n1] [data-test=triage]").trigger("click");
    // Another write (here a bulk add) changes the item's topics while the form is open.
    await wrapper.find("[data-test=row-n1] [data-test=select]").setValue(true);
    await wrapper.find("[data-test=bulk-topics] [data-test=topic-check-b]").setValue(true);
    await wrapper.find("[data-test=bulk-add-topics]").trigger("click");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { topics: ["a", "b"] } });
    await wrapper.find("[data-test=triage-ignored]").setValue(true);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { status: "ignored" } });
  });

  it("holds the filters, the selection and the topic choice while a bulk run is on; the summary outlives the list", async () => {
    const n1 = newsSummary("n1");
    let release: (() => void) | undefined;
    const fn = mockApi({
      ...TREE,
      [LIST]: { body: page([n1]) },
      "GET /api/news?status=analyzed&sort=published_desc&offset=0&limit=50": { body: page([]) },
      "PUT /api/news/n1/topics": (body) => new Promise<Reply>((resolve) => (release = () => resolve(triaged(n1, body as object)))),
    });
    const { wrapper, router } = await mountApp("/news", spaceCtx("editor"));
    await wrapper.find("[data-test=select]").setValue(true);
    await wrapper.find("[data-test=bulk-ignore]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=bulk-progress]").exists()).toBe(true);
    expect(wrapper.find("[data-test=filters] fieldset").attributes("disabled")).toBeDefined();
    expect(wrapper.find("[data-test=bulk-topics] fieldset").attributes("disabled")).toBeDefined();
    expect(wrapper.find("[data-test=select]").attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=filter-status]").setValue("analyzed");
    await wrapper.find("[data-test=filters]").trigger("submit");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({});
    expect(calls(fn).filter((c) => c.includes("status=analyzed"))).toEqual([]);
    release!();
    await flushPromises();
    expect(wrapper.find("[data-test=filters] fieldset").attributes("disabled")).toBeUndefined();
    await wrapper.find("[data-test=filter-status]").setValue("analyzed");
    await flushPromises();
    expect(router.currentRoute.value.query).toMatchObject({ status: "analyzed" });
    expect(wrapper.find("[data-test=row-n1]").exists()).toBe(false);
    expect(wrapper.find("[data-test=bulk-summary]").text()).toContain("Changed: 1, unchanged: 0, failed: 0.");
  });

  it("keeps the disabled topic menu shut, by keyboard too", async () => {
    mockApi({ ...TREE, [LIST]: { body: page([newsSummary("n1")]) } });
    const { wrapper } = await mountApp("/news", spaceCtx("editor"));
    const toggle = wrapper.find("[data-test=bulk-topics-toggle]");
    const click = () => {
      const event = new MouseEvent("click", { bubbles: true, cancelable: true });
      toggle.element.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(toggle.attributes("aria-disabled")).toBe("true");
    expect(click()).toBe(true);
    await wrapper.find("[data-test=select]").setValue(true);
    expect(toggle.attributes("aria-disabled")).toBeUndefined();
    expect(click()).toBe(false);
  });

  it("marks a row a triage took out of the filter, keeps the total and skips it in select all", async () => {
    const n1 = newsSummary("n1");
    mockApi({
      ...TREE,
      "GET /api/news?status=new&offset=0&limit=50": { body: { items: [n1, newsSummary("n2")], total: 7 } },
      "PUT /api/news/n1/topics": (body) => triaged(n1, body as object),
    });
    const { wrapper } = await mountApp("/news?status=new", spaceCtx("editor"));
    expect(wrapper.find("[data-test=out-of-filter]").exists()).toBe(false);
    await wrapper.find("[data-test=row-n1] [data-test=triage]").trigger("click");
    await wrapper.find("[data-test=triage-form] [data-test=topic-check-a]").setValue(true);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=row-n1] [data-test=out-of-filter]").text()).toBe("No longer matches the filter.");
    expect(wrapper.find("[data-test=row-n2] [data-test=out-of-filter]").exists()).toBe(false);
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 7");
    await wrapper.find("[data-test=select-all]").setValue(true);
    expect(wrapper.find("[data-test=selected]").text()).toBe("Selected: 1");
    expect((wrapper.find("[data-test=row-n2] [data-test=select]").element as HTMLInputElement).checked).toBe(true);
  });
});

describe("news item actions", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("are the editors': a viewer sees none, but the source link", async () => {
    mockApi({ "GET /api/news/n1": { body: newsView("n1") } });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
    expect(wrapper.find("[data-test=source]").attributes("href")).toBe("/sources/x.cz");
  });

  it("triages from the detail", async () => {
    const fn = mockApi({
      ...TREE,
      "GET /api/news/n1": { body: newsView("n1", { tags: [{ slug: "x", name: "X", color: "#000" }] }) },
      "PUT /api/news/n1/topics": { body: { ...newsView("n1", { topics: ["a"], status: "triaged" }), warnings: [{ field: "tags", code: "unknown_tag", value: "gone" }] } },
    });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("editor"));
    await wrapper.find("[data-test=actions] [data-test=triage]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=topic-check-a]").setValue(true);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { topics: ["a"] } });
    expect(wrapper.find("[data-test=status]").text()).toBe("triaged");
    expect(wrapper.find("[data-test=warning]").text()).toContain("gone");
  });

  it("refetches the article, then polls it", async () => {
    let pending = false;
    const fn = mockApi({
      "GET /api/news/n1": () => ({ body: newsView("n1", { article_status: pending ? "pending" : "failed", article_error: "HTTP 404" }) }),
      "POST /api/news/n1/refetch": () => {
        pending = true;
        return { body: newsView("n1", { article_status: "pending" }) };
      },
    });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("editor"));
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
    await wrapper.find("[data-test=refetch]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("POST /api/news/n1/refetch");
    expect(wrapper.find("[data-test=polling]").exists()).toBe(true);
  });

  it("restores an ignored item from its page, then polls its article", async () => {
    const fn = mockApi({
      ...TREE,
      "GET /api/news/n1": { body: newsView("n1", { status: "ignored", article_status: "skipped", article_markdown: null }) },
      "PUT /api/news/n1/topics": { body: { ...newsView("n1", { status: "new", article_status: "pending", article_markdown: null }), warnings: [] } },
    });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("editor"));
    expect(wrapper.find("[data-test=polling]").exists()).toBe(false);
    await wrapper.find("[data-test=actions] [data-test=triage]").trigger("click");
    await flushPromises();
    await wrapper.find("[data-test=triage-ignored]").setValue(false);
    await wrapper.find("[data-test=triage-form]").trigger("submit");
    await flushPromises();
    expect(sentBodies(fn)).toEqual({ "/api/news/n1/topics": { status: "new" } });
    expect(wrapper.find("[data-test=article-status]").text()).toBe("article pending");
    expect(wrapper.find("[data-test=polling]").exists()).toBe(true);
  });

  it.each([
    ["news_ignored", "An ignored item is not fetched: restore it first."],
    ["fetch_disabled", "Fetching articles is disabled for this source."],
  ])("explains a refused refetch (%s)", async (code, text) => {
    mockApi({ "GET /api/news/n1": { body: newsView("n1") }, "POST /api/news/n1/refetch": { status: 409, body: { code } } });
    const { wrapper } = await mountApp("/news/n1", spaceCtx("editor"));
    await wrapper.find("[data-test=refetch]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=action-error]").text()).toBe(text);
  });

  it("deletes after confirmation and goes back to the list", async () => {
    const fn = mockApi({ "GET /api/news/n1": { body: newsView("n1") }, "DELETE /api/news/n1": { status: 204 }, [LIST]: { body: page([]) } });
    const { wrapper, router } = await mountApp("/news/n1", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=actions]");
    await arrive(router, "/news");
    expect(calls(fn)).toContain("DELETE /api/news/n1");
  });
});
