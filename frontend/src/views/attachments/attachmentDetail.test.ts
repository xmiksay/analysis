import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { attachmentView, page, tag } from "@/test/content";
import { arrive, confirmIn, setMarkdown, submit } from "@/test/forms";

const SHA = "c0".repeat(32);
const DETAIL = "GET /api/attachments/a1";

describe("attachment detail", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the metadata, the download, the description, the extracted markdown with its figures and the backlinks", async () => {
    mockApi({
      [DETAIL]: {
        body: attachmentView("a1", {
          title: "Q3 report",
          description: "See [the analysis](/analyses/q3).",
          markdown: `Intro ![fig](/api/attachments/a1/figures/${SHA}) and ![other](/api/attachments/b2/figures/${SHA})`,
          markdown_total: 12345,
          backlinks: [{ kind: "attachment", key: "b2", title: "Other file" }],
          backlinks_total: 1,
        }),
      },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=heading]").text()).toBe("Q3 report");
    expect(wrapper.find("[data-test=filename]").text()).toBe("a1.pdf");
    expect(wrapper.find("[data-test=download]").attributes("href")).toBe("/api/attachments/a1/file");
    expect(wrapper.find("[data-test=description] a").attributes("href")).toBe("/analyses/q3");
    expect(wrapper.find("[data-test=markdown-total]").text()).toBe("12,345 characters");
    const md = wrapper.find("[data-test=markdown]");
    // Only this attachment's figures are images; another one's stays a link.
    expect(md.findAll("img").map((i) => i.attributes("src"))).toEqual([`/api/attachments/a1/figures/${SHA}`]);
    expect(md.find("a").attributes("href")).toBe(`/api/attachments/b2/figures/${SHA}`);
    const backlink = wrapper.find("[data-test=backlinks] li");
    expect(backlink.text()).toContain("attachment");
    expect(backlink.find("a").attributes("href")).toBe("/attachments/b2");
    // A viewer gets no write actions.
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
  });

  it("shows a document kept as markdown: no download, no image, no re-extract or drop action", async () => {
    mockApi({ [DETAIL]: { body: attachmentView("a1", { file_deleted_at: "2026-12-04T10:00:00Z" }) } });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("owner"));
    expect(wrapper.find("[data-test=markdown]").text()).toContain("Extracted text.");
    expect(wrapper.find("[data-test=download]").exists()).toBe(false);
    expect(wrapper.find("[data-test=markdown-only]").text()).toContain("the original file is not stored");
    expect(wrapper.find("[data-test=image]").exists()).toBe(false);
    expect(wrapper.find("[data-test=edit]").exists()).toBe(true);
    expect(wrapper.find("[data-test=delete]").exists()).toBe(true);
    // The removed actions: extracting again and keeping only the markdown.
    expect(wrapper.find("[data-test=extract]").exists()).toBe(false);
    expect(wrapper.find("[data-test=drop-file]").exists()).toBe(false);
    expect(wrapper.text()).not.toContain("Extract again");
    expect(wrapper.text()).not.toContain("Keep only the markdown");
  });

  it("shows an image attachment and its download", async () => {
    mockApi({
      [DETAIL]: { body: attachmentView("a1", { title: "Chart", content_type: "image/png", extract_status: "none", markdown: null, markdown_total: null }) },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("viewer"));
    const img = wrapper.find("[data-test=image]");
    expect(img.attributes("src")).toBe("/api/attachments/a1/file");
    expect(img.attributes("alt")).toBe("Chart");
    expect(wrapper.find("[data-test=download]").attributes("href")).toBe("/api/attachments/a1/file");
    expect(wrapper.find("[data-test=extraction]").exists()).toBe(false);
  });

  it("keeps a legacy failed extraction's error and its downloadable file", async () => {
    mockApi({
      [DETAIL]: { body: attachmentView("a1", { extract_status: "failed", extract_error: "no readable content", markdown: null, markdown_total: null }) },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    expect(wrapper.find("[data-test=extract-status]").text()).toBe("extraction failed");
    expect(wrapper.find("[data-test=extract-error]").text()).toBe("no readable content");
    expect(wrapper.find("[data-test=download]").exists()).toBe(true);
    expect(wrapper.find("[data-test=image]").exists()).toBe(false);
  });

  it("forgets a failed action when another attachment opens in the same view", async () => {
    mockApi({
      [DETAIL]: { body: attachmentView("a1") },
      "GET /api/attachments/b2": { body: attachmentView("b2", { title: "Other" }) },
      "DELETE /api/attachments/a1": { status: 409, body: { code: "conflict" } },
    });
    const { wrapper, router } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=delete]");
    expect(wrapper.find("[data-test=action-error]").exists()).toBe(true);
    await router.push("/attachments/b2");
    await flushPromises();
    expect(wrapper.find("[data-test=heading]").text()).toBe("Other");
    expect(wrapper.find("[data-test=action-error]").exists()).toBe(false);
  });

  it("deletes after a confirmation and goes to the list", async () => {
    const fn = mockApi({
      [DETAIL]: { body: attachmentView("a1") },
      "DELETE /api/attachments/a1": { status: 204 },
      "GET /api/attachments": { body: page([]) },
    });
    const { wrapper, router } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=delete]");
    await arrive(router, "/attachments");
    expect(pageCalls(fn)).toContain("DELETE /api/attachments/a1");
  });
});

describe("attachment edit form", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("merges only the changed metadata and goes back to the detail", async () => {
    const stored = attachmentView("a1", { title: "Old", description: "Desc", tags: [{ slug: "t1", name: "T1", color: "#123456" }] });
    let put: unknown = null;
    mockApi({
      [DETAIL]: { body: stored },
      "GET /api/tags": { body: page([tag("t1"), tag("t2")]) },
      "PUT /api/attachments/a1": (body) => {
        put = body;
        return { body: { ...attachmentView("a1", { title: "New" }), warnings: [{ code: "link_unknown", field: "description", value: "/analyses/x" }] } };
      },
    });
    const { wrapper, router } = await mountApp("/attachments/a1/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=edit-title]").setValue("New");
    await setMarkdown(wrapper, "description", "See [x](/analyses/x).");
    await wrapper.find("[data-test=tag-t2]").trigger("click");
    await submit(wrapper, "attachment-form");
    await arrive(router, "/attachments/a1");
    expect(put).toEqual({ title: "New", description: "See [x](/analyses/x).", tags: ["t1", "t2"] });
    expect(wrapper.find("[data-test=warning]").text()).toContain("Description");
  });

  it("sends nothing when nothing changed", async () => {
    const fn = mockApi({ [DETAIL]: { body: attachmentView("a1") } });
    const { wrapper, router } = await mountApp("/attachments/a1/edit", spaceCtx("editor"));
    await submit(wrapper, "attachment-form");
    await arrive(router, "/attachments/a1");
    expect(pageCalls(fn).filter((c) => c.startsWith("PUT"))).toEqual([]);
  });
});
