import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, pageView, tag, topic, topicDetail, version } from "@/test/content";
import { arrive, confirmIn, fieldError, setMarkdown, submit } from "@/test/forms";

const T = topic("t", { description: "Old **text**", tags: [{ slug: "x", name: "X", color: "#112233" }] });
const TOPICS = page([T, topic("u")]);
const TAGS = page([tag("x"), tag("y")]);

describe("topic form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("creates a topic under the preselected parent, slug from the title, and shows the save warnings", async () => {
    const put = vi.fn(() => ({
      status: 201,
      body: { ...topic("my-topic"), warnings: [{ field: "tags", code: "unknown_tag", value: "zz" }] },
    }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "PUT /api/topics/my-topic": put,
      // Free before the write (a fresh GET, not the cached tree), the new topic after it.
      "GET /api/topics/my-topic": () =>
        put.mock.calls.length ? { body: topicDetail("my-topic") } : { status: 404, body: { code: "not_found" } },
    });
    const { wrapper, router } = await mountApp("/new/topic?parent=t", spaceCtx("editor"));
    expect(wrapper.find<HTMLSelectElement>("[data-test=parent]").element.value).toBe("t");
    await wrapper.find("[data-test=field-title] input").setValue("My Topic");
    expect(wrapper.find<HTMLInputElement>("[data-test=slug]").element.value).toBe("my-topic");
    await wrapper.find("[data-test=tag-y]").trigger("click");
    await setMarkdown(wrapper, "description", "About *it*.");
    await submit(wrapper, "topic-form");

    expect(put).toHaveBeenCalledWith({ title: "My Topic", parent: "t", tags: ["y"], description: "About *it*." });
    await arrive(router, "/topics/my-topic");
    expect(wrapper.find("[data-test=save-notice]").text()).toContain("Tags: the unknown tag zz was dropped.");
    await wrapper.find("[data-test=notice-dismiss]").trigger("click");
    expect(wrapper.find("[data-test=save-notice]").exists()).toBe(false);
  });

  it("refuses a slug that is taken instead of merging into that topic", async () => {
    const fn = mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/tags": { body: TAGS }, "GET /api/topics/u": { body: topicDetail("u") } });
    const { wrapper } = await mountApp("/new/topic", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("U");
    await submit(wrapper, "topic-form");
    expect(fieldError(wrapper, "slug")).toBe("This slug is already used.");
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual([]);
  });

  it("sends only the changed fields of an edit; a cleared text is null, emptied tags []", async () => {
    const put = vi.fn(() => ({ body: { ...topic("t"), warnings: [] } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "PUT /api/topics/t": put,
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
    });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    expect(wrapper.find("[data-test=slug]").exists()).toBe(false);
    // The topic itself is no parent option.
    expect(wrapper.findAll("[data-test=parent] option").map((o) => o.attributes("value"))).toEqual(["", "u"]);
    await wrapper.find("[data-test=field-title] input").setValue("Renamed");
    await wrapper.find("[data-test=tag-x]").trigger("click");
    await setMarkdown(wrapper, "description", "");
    await submit(wrapper, "topic-form");
    expect(put).toHaveBeenCalledWith({ title: "Renamed", tags: [], description: null });
    await arrive(router, "/topics/t");
    expect(wrapper.find("[data-test=save-notice]").exists()).toBe(false);
  });

  it("shows validation errors next to their fields", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "PUT /api/topics/t": { status: 422, body: { code: "validation", fields: { title: "required", parent: "too_deep" } } },
    });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("");
    await submit(wrapper, "topic-form");
    expect(fieldError(wrapper, "title")).toBe("Enter a title.");
    expect(fieldError(wrapper, "parent")).toBe("The topic tree would be deeper than 8 levels.");
    expect(wrapper.find("[data-test=form-error]").text()).toBe("Check the entered values.");
    expect(router.currentRoute.value.path).toBe("/topics/t/edit");
  });

  it("asks before leaving unsaved changes", async () => {
    mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/tags": { body: TAGS }, "GET /api/topics/t": { body: topicDetail("t", { topic: T }) } });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await router.push("/search");
    expect(router.currentRoute.value.path).toBe("/search");

    await router.push("/topics/t/edit");
    await flushPromises();
    await wrapper.find("[data-test=field-title] input").setValue("Changed");
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    await router.push("/search");
    expect(confirm).toHaveBeenCalledWith("You have unsaved changes. Leave anyway?");
    expect(router.currentRoute.value.path).toBe("/topics/t/edit");
    confirm.mockReturnValue(true);
    await router.push("/search");
    expect(router.currentRoute.value.path).toBe("/search");
  });

  it("fills an edit from the topic read fresh, not the cached tree, so a save keeps another writer's change", async () => {
    const fresh = topic("t", { description: "Newer text", tags: [{ slug: "y", name: "Y", color: "#112233" }] });
    const put = vi.fn(() => ({ body: { ...fresh, title: "Renamed", warnings: [] } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: fresh }) },
      "PUT /api/topics/t": put,
    });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await vi.waitFor(() => expect(wrapper.find("[data-test=field-description] .ProseMirror").text()).toBe("Newer text"));
    await wrapper.find("[data-test=tag-x]").trigger("click");
    await submit(wrapper, "topic-form");
    expect(put).toHaveBeenCalledWith({ tags: ["y", "x"] });
    await arrive(router, "/topics/t");
  });

  it("asks before switching the same form to another record", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "GET /api/topics/u": { body: topicDetail("u") },
    });
    const { wrapper, router } = await mountApp("/topics/t/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("Changed");
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    await router.push("/topics/u/edit");
    expect(confirm).toHaveBeenCalledOnce();
    expect(router.currentRoute.value.path).toBe("/topics/t/edit");
    expect(wrapper.find<HTMLInputElement>("[data-test=field-title] input").element.value).toBe("Changed");
    await router.push("/topics/t/edit?x=1");
    expect(confirm).toHaveBeenCalledOnce();
    confirm.mockReturnValue(true);
    await router.push("/topics/u/edit");
    await flushPromises();
    expect(router.currentRoute.value.path).toBe("/topics/u/edit");
    expect(wrapper.find<HTMLInputElement>("[data-test=field-title] input").element.value).toBe("U");
  });
});

describe("topic actions", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("explains why a topic with subtopics cannot be deleted", async () => {
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "DELETE /api/topics/t": { status: 409, body: { code: "topic_has_children" } },
    });
    const { wrapper, router } = await mountApp("/topics/t", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=topic-actions]");
    expect(wrapper.find("[data-test=action-error]").text()).toBe("The topic has subtopics: move or delete them first.");
    expect(router.currentRoute.value.path).toBe("/topics/t");
  });

  it("deletes a topic and reloads the tree", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/u": { body: topicDetail("u") },
      "DELETE /api/topics/u": { status: 204 },
      "GET /api/dashboard": { body: {} },
    });
    const { wrapper, router } = await mountApp("/topics/u", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=topic-actions]");
    expect(calls(fn)).toContain("DELETE /api/topics/u");
    expect(calls(fn).filter((c) => c === "GET /api/topics")).toHaveLength(2);
    await arrive(router, "/");
  });

  it("moves a topic among its siblings by renumbering their positions", async () => {
    const put = vi.fn(() => ({ body: { ...topic("t"), warnings: [] } }));
    mockApi({ "GET /api/topics": { body: TOPICS }, "GET /api/topics/u": { body: topicDetail("u") }, "PUT /api/topics/t": put });
    const { wrapper } = await mountApp("/topics/u", spaceCtx("editor"));
    // Both roots sit at position 0, shown by title: t, u.
    expect(wrapper.find("[data-test=move-down]").attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=move-up]").trigger("click");
    await flushPromises();
    expect(put).toHaveBeenCalledWith({ position: 1 });
  });
});

describe("overview page and review forms", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("creates an overview page", async () => {
    const put = vi.fn(() => ({ status: 201, body: { ...pageView("t", "outlook"), warnings: [] } }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "PUT /api/topics/t/overview/outlook": put,
      "GET /api/topics/t/overview/outlook/versions": { body: page([version("v1", true)]) },
    });
    const { wrapper, router } = await mountApp("/topics/t/new-page", spaceCtx("editor"));
    await wrapper.find("[data-test=field-title] input").setValue("Outlook");
    await setMarkdown(wrapper, "body", "# Outlook\n\nText.");
    await submit(wrapper, "page-form");
    expect(put).toHaveBeenCalledWith({ title: "Outlook", body: "# Outlook\n\nText." });
    await arrive(router, "/topics/t/overview/outlook");
  });

  it("writes the first review and shows its version in the history", async () => {
    let written = false;
    const put = vi.fn(() => {
      written = true;
      return { status: 201, body: { ...pageView("t", null, { body: "Digest." }), warnings: [] } };
    });
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "GET /api/topics/t/review": () =>
        written ? { body: pageView("t", null, { body: "Digest." }) } : { status: 404, body: { code: "not_found" } },
      "PUT /api/topics/t/review": put,
      "GET /api/topics/t/review/versions": { body: page([version("v1", true)]) },
    });
    const { wrapper, router } = await mountApp("/topics/t/review/edit", spaceCtx("editor"));
    expect(wrapper.find("[data-test=field-title] input").exists()).toBe(false);
    await setMarkdown(wrapper, "body", "Digest.");
    await submit(wrapper, "page-form");
    expect(put).toHaveBeenCalledWith({ body: "Digest." });
    await arrive(router, "/topics/t/review");
    expect(wrapper.find("[data-test=body]").text()).toBe("Digest.");
    expect(wrapper.text()).toContain("author v1");
  });

  it("edits a page: only the changed fields, link warnings shown", async () => {
    const put = vi.fn(() => ({
      body: { ...pageView("t", "p"), warnings: [{ field: "body", code: "link_unknown", value: "/analyses/nope" }] },
    }));
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/tags": { body: TAGS },
      "GET /api/topics/t/overview/p": { body: pageView("t", "p", { summary: "Sum" }) },
      "PUT /api/topics/t/overview/p": put,
      "GET /api/topics/t/overview/p/versions": { body: page([version("v3", true), version("v2")]) },
    });
    const { wrapper, router } = await mountApp("/topics/t/overview/p/edit", spaceCtx("editor"));
    await setMarkdown(wrapper, "summary", "");
    await setMarkdown(wrapper, "body", "See [x](/analyses/nope).");
    await submit(wrapper, "page-form");
    expect(put).toHaveBeenCalledWith({ summary: null, body: "See [x](/analyses/nope)." });
    await arrive(router, "/topics/t/overview/p");
    expect(wrapper.find("[data-test=save-notice]").text()).toContain("Text: the link /analyses/nope points to no record (yet).");
  });

  it("deletes an overview page after confirming", async () => {
    const fn = mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t": { body: topicDetail("t", { topic: T }) },
      "GET /api/topics/t/overview/p": { body: pageView("t", "p") },
      "GET /api/topics/t/overview/p/versions": { body: page([version("v1", true)]) },
      "DELETE /api/topics/t/overview/p": { status: 204 },
    });
    const { wrapper, router } = await mountApp("/topics/t/overview/p", spaceCtx("editor"));
    await wrapper.find("[data-test=delete] [data-test=confirm-open]").trigger("click");
    expect(wrapper.find("[data-test=confirm-message]").text()).toBe("Delete the page Page p with all its versions?");
    await wrapper.find("[data-test=confirm-no]").trigger("click");
    expect(calls(fn)).not.toContain("DELETE /api/topics/t/overview/p");
    await confirmIn(wrapper, "[data-test=delete]");
    expect(calls(fn)).toContain("DELETE /api/topics/t/overview/p");
    await arrive(router, "/topics/t");
  });

  it("reorders the overview pages of a topic", async () => {
    const putP = vi.fn(() => ({ body: { ...pageView("t", "p"), warnings: [] } }));
    const putQ = vi.fn(() => ({ body: { ...pageView("t", "q"), warnings: [] } }));
    const summary = (slug: string, position: number) => ({
      slug, title: slug, summary: "", position, tags: [], updated_at: "2026-12-01T10:00:00Z", stale: false, newer_analyses: 0,
    });
    mockApi({
      "GET /api/topics": { body: TOPICS },
      "GET /api/topics/t": { body: topicDetail("t", { pages: [summary("p", 0), summary("q", 1)] }) },
      "PUT /api/topics/t/overview/p": putP,
      "PUT /api/topics/t/overview/q": putQ,
    });
    const { wrapper } = await mountApp("/topics/t", spaceCtx("editor"));
    await wrapper.find("[data-test=order-q] [data-test=page-up]").trigger("click");
    await flushPromises();
    expect(putQ).toHaveBeenCalledWith({ position: 0 });
    expect(putP).toHaveBeenCalledWith({ position: 1 });
  });
});
