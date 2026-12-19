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

  it("shows a failed extraction's error and a dropped file", async () => {
    mockApi({
      [DETAIL]: { body: attachmentView("a1", { extract_status: "failed", extract_error: "no readable content", markdown: null, markdown_total: null, file_deleted_at: "2026-12-04T10:00:00Z" }) },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    expect(wrapper.find("[data-test=extract-error]").text()).toBe("no readable content");
    expect(wrapper.find("[data-test=download]").exists()).toBe(false);
    expect(wrapper.find("[data-test=file-deleted]").exists()).toBe(true);
    // Without the file nothing can be extracted or dropped.
    expect(wrapper.find("[data-test=extract]").exists()).toBe(false);
    expect(wrapper.find("[data-test=drop-file]").exists()).toBe(false);
  });

  it("offers neither extraction nor dropping for a file that is not a PDF", async () => {
    mockApi({ [DETAIL]: { body: attachmentView("a1", { content_type: "image/png", extract_status: "none", markdown: null, markdown_total: null }) } });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    expect(wrapper.find("[data-test=edit]").exists()).toBe(true);
    expect(wrapper.find("[data-test=extraction]").exists()).toBe(false);
    expect(wrapper.find("[data-test=extract]").exists()).toBe(false);
    expect(wrapper.find("[data-test=drop-file]").exists()).toBe(false);
  });

  it("extracts again and polls while pending", async () => {
    const fn = mockApi({
      [DETAIL]: { body: attachmentView("a1") },
      "POST /api/attachments/a1/extract": { body: attachmentView("a1", { extract_status: "pending" }) },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await wrapper.find("[data-test=extract]").trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toContain("POST /api/attachments/a1/extract");
    expect(wrapper.find("[data-test=extract-status]").text()).toBe("extracting");
    expect(wrapper.find("[data-test=polling]").exists()).toBe(true);
    wrapper.unmount();
  });

  it("maps a refused extraction to its message", async () => {
    mockApi({ [DETAIL]: { body: attachmentView("a1") }, "POST /api/attachments/a1/extract": { status: 409, body: { code: "file_deleted" } } });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await wrapper.find("[data-test=extract]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=action-error]").text()).toBe("The original file was deleted: only the markdown is kept.");
  });

  it("forgets a failed action when another attachment opens in the same view", async () => {
    mockApi({
      [DETAIL]: { body: attachmentView("a1") },
      "GET /api/attachments/b2": { body: attachmentView("b2", { title: "Other" }) },
      "POST /api/attachments/a1/extract": { status: 409, body: { code: "file_deleted" } },
    });
    const { wrapper, router } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await wrapper.find("[data-test=extract]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=action-error]").exists()).toBe(true);
    await router.push("/attachments/b2");
    await flushPromises();
    expect(wrapper.find("[data-test=heading]").text()).toBe("Other");
    expect(wrapper.find("[data-test=action-error]").exists()).toBe(false);
  });

  it("keeps only the markdown after a confirmation that warns the file is gone for good", async () => {
    const fn = mockApi({
      [DETAIL]: { body: attachmentView("a1", { markdown_total: 4200 }) },
      "DELETE /api/attachments/a1/file": { body: attachmentView("a1", { markdown_total: 4200, file_deleted_at: "2026-12-04T10:00:00Z" }) },
    });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await wrapper.find("[data-test=drop-file] [data-test=confirm-open]").trigger("click");
    const message = wrapper.find("[data-test=drop-file] [data-test=confirm-message]").text();
    expect(message).toContain("for good");
    expect(message).toContain("4,200 characters");
    expect(message).toContain("truncated or imperfect");
    // Cancel sends nothing.
    await wrapper.find("[data-test=drop-file] [data-test=confirm-no]").trigger("click");
    expect(pageCalls(fn)).not.toContain("DELETE /api/attachments/a1/file");

    await confirmIn(wrapper, "[data-test=drop-file]");
    expect(pageCalls(fn)).toContain("DELETE /api/attachments/a1/file");
    expect(wrapper.find("[data-test=download]").exists()).toBe(false);
    expect(wrapper.find("[data-test=file-deleted]").exists()).toBe(true);
    expect(wrapper.find("[data-test=drop-file]").exists()).toBe(false);
  });

  it("maps a refused drop (409 extraction_not_ok)", async () => {
    mockApi({ [DETAIL]: { body: attachmentView("a1") }, "DELETE /api/attachments/a1/file": { status: 409, body: { code: "extraction_not_ok" } } });
    const { wrapper } = await mountApp("/attachments/a1", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=drop-file]");
    expect(wrapper.find("[data-test=action-error]").text()).toContain("only after a successful extraction");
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
