import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import { MAX_FILE_BYTES } from "@/content/attachments";
import { calls, mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { attachmentSummary, attachmentView, page, tag } from "@/test/content";
import { arrive } from "@/test/forms";
import { setLocale } from "@/i18n";

const LIST = "GET /api/attachments?offset=0&limit=50";
const saved = (id: string, o = {}) => ({ ...attachmentView(id, o), warnings: [] });

/** Puts `file` into the add form's file input. */
async function pickFile(wrapper: VueWrapper, file: File): Promise<void> {
  const input = wrapper.find<HTMLInputElement>("[data-test=file]");
  Object.defineProperty(input.element, "files", { value: [file], configurable: true });
  await input.trigger("change");
}

const sentForm = (fn: ReturnType<typeof mockApi>) =>
  fn.mock.calls.find(([url, init]) => url === "/api/attachments" && init?.method === "POST")?.[1]?.body as FormData;

async function openAdd(role: "editor" | "owner" = "editor", replies = {}) {
  const fn = mockApi({ [LIST]: { body: page([]) }, "GET /api/tags": { body: page([tag("t1")]) }, ...replies });
  const app = await mountApp("/attachments", spaceCtx(role));
  await app.wrapper.find("[data-test=add]").trigger("click");
  return { fn, ...app };
}

describe("attachments list", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the attachments with type, size and extraction; loads more", async () => {
    const first = Array.from({ length: 50 }, (_, i) => attachmentSummary(`a${i}`));
    first[0] = attachmentSummary("a0", { title: "Report", file_deleted_at: "2026-12-04T10:00:00Z", size: 3 * 1024 * 1024 });
    mockApi({
      [LIST]: { body: { items: first, total: 51 } },
      "GET /api/attachments?offset=50&limit=50": { body: { items: [attachmentSummary("z", { extract_status: "none", content_type: "image/png" })], total: 51 } },
    });
    const { wrapper } = await mountApp("/attachments", spaceCtx("viewer"));
    const row = wrapper.find("[data-test=attachment-a0]");
    expect(row.text()).toContain("Report");
    expect(row.text()).toContain("a0.pdf");
    expect(row.text()).toContain("application/pdf");
    expect(row.text()).toContain("3 MiB");
    expect(row.find("[data-test=extract-status]").text()).toBe("extracted");
    // A document never keeps its file: that is no marker of its own.
    expect(row.find("[data-test=file-deleted]").exists()).toBe(false);
    expect(row.find("a").attributes("href")).toBe("/attachments/a0");
    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(wrapper.findAll("[data-test=attachment-list] > li")).toHaveLength(51);
    expect(wrapper.find("[data-test=attachment-z] [data-test=extract-status]").exists()).toBe(false);
  });

  it("filters by text, tag and content type through the URL", async () => {
    const fn = mockApi({ "GET /api/tags": { body: page([tag("t1")]) } });
    const { wrapper, router } = await mountApp("/attachments?q=chip&tag=t1", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/attachments?q=chip&tag=t1&offset=0&limit=50");
    await wrapper.find("[data-test=filter-content_type]").setValue("image/");
    await flushPromises();
    expect(router.currentRoute.value.query).toEqual({ q: "chip", tag: "t1", content_type: "image/" });
    expect(calls(fn)).toContain("GET /api/attachments?q=chip&tag=t1&content_type=image%2F&offset=0&limit=50");
  });

  it("gives a viewer no add action", async () => {
    mockApi({ [LIST]: { body: page([attachmentSummary("a1")]) } });
    const { wrapper } = await mountApp("/attachments", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=add]").exists()).toBe(false);
    expect(wrapper.find("[data-test=add-attachment]").exists()).toBe(false);
  });
});

describe("adding an attachment", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("uploads a file as multipart with the optional fields and opens the new attachment", async () => {
    const { fn, wrapper, router } = await openAdd("editor", {
      "POST /api/attachments": { status: 201, body: saved("a1") },
      "GET /api/attachments/a1": { body: attachmentView("a1") },
    });
    await pickFile(wrapper, new File(["%PDF-1.7"], "report.pdf", { type: "application/pdf" }));
    expect(wrapper.find("[data-test=picked]").text()).toContain("report.pdf");
    await wrapper.find("[data-test=add-title]").setValue("Q3 report");
    await wrapper.find("[data-test=description]").setValue("About *Q3*.");
    await wrapper.find("[data-test=tag-t1]").trigger("click");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await arrive(router, "/attachments/a1");

    const form = sentForm(fn);
    expect((form.get("file") as File).name).toBe("report.pdf");
    expect(form.get("title")).toBe("Q3 report");
    expect(form.get("description")).toBe("About *Q3*.");
    expect(form.getAll("tags")).toEqual(["t1"]);
    expect(wrapper.find("[data-test=heading]").text()).toBe("Attachment a1");
    expect(wrapper.find("[data-test=notice-existed]").exists()).toBe(false);
  });

  it("leaves blank optional fields out of the upload", async () => {
    const { fn, wrapper } = await openAdd("editor", { "POST /api/attachments": { status: 201, body: saved("a1") } });
    await pickFile(wrapper, new File(["x"], "a.txt"));
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect([...sentForm(fn).keys()]).toEqual(["file"]);
  });

  it("says when the space already had these bytes (200: the existing attachment, unchanged)", async () => {
    const { wrapper, router } = await openAdd("editor", {
      "POST /api/attachments": { status: 200, body: saved("old", { title: "Old title" }) },
      "GET /api/attachments/old": { body: attachmentView("old", { title: "Old title" }) },
    });
    await pickFile(wrapper, new File(["x"], "a.pdf"));
    await wrapper.find("[data-test=add-title]").setValue("New title");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await arrive(router, "/attachments/old");
    expect(wrapper.find("[data-test=notice-existed]").text()).toContain("this is the existing attachment, unchanged");
    expect(wrapper.find("[data-test=heading]").text()).toBe("Old title");
  });

  it("refuses a file over 50 MiB before sending it", async () => {
    const { fn, wrapper } = await openAdd();
    const big = new File(["x"], "big.pdf");
    Object.defineProperty(big, "size", { value: MAX_FILE_BYTES + 1 });
    await pickFile(wrapper, big);
    expect(wrapper.find("[data-test=field-file] [data-test=field-error]").text()).toBe("The file is larger than 50 MiB.");
    expect(wrapper.find("[data-test=add-submit]").attributes("disabled")).toBeDefined();
    expect(pageCalls(fn).filter((c) => c.startsWith("POST"))).toEqual([]);
  });

  it("asks for a file when none is picked", async () => {
    const { fn, wrapper } = await openAdd();
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=field-file] [data-test=field-error]").text()).toBe("Pick a file.");
    expect(pageCalls(fn).filter((c) => c.startsWith("POST"))).toEqual([]);
  });

  it.each([
    [409, { code: "storage_not_configured" }, "No file storage is configured"],
    [422, { code: "too_many_attachments" }, "maximum of 1000 attachments"],
    [408, { code: "request_timeout" }, "more than 5 minutes"],
    [503, { code: "busy" }, "The server is busy"],
    [413, "Request Entity Too Large", "at most 50 MiB"],
  ])("maps a %i upload failure to its message", async (status, body, text) => {
    const { wrapper, router } = await openAdd("editor", { "POST /api/attachments": { status, body } });
    await pickFile(wrapper, new File(["x"], "a.pdf"));
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=add-error]").text()).toContain(text);
    expect(router.currentRoute.value.path).toBe("/attachments");
  });

  it("puts a validation failure next to its field", async () => {
    const { wrapper } = await openAdd("editor", {
      "POST /api/attachments": { status: 422, body: { code: "validation", fields: { file: "too_large" } } },
    });
    await pickFile(wrapper, new File(["x"], "a.pdf"));
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=field-file] [data-test=field-error]").text()).toBe("The file is larger than 50 MiB.");
  });

  it.each([
    ["unsupported_type", "en", "This file type is not accepted"],
    ["not a readable PDF", "en", "The file is not a readable PDF."],
    ["more than 300 pages", "cs", "PDF má víc než 300 stran."],
    ["processing timed out", "en", "took too long"],
    ["something new", "en", "something new"],
  ])("puts a refused file (%s) next to the file field, localized (%s)", async (reason, lang, text) => {
    const { wrapper } = await openAdd("editor", {
      "POST /api/attachments": { status: 422, body: { code: "validation", fields: { file: reason } } },
    });
    setLocale(lang as "cs" | "en");
    await pickFile(wrapper, new File(["x"], "a.pdf"));
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=field-file] [data-test=field-error]").text()).toContain(text);
  });

  it("shows a downloaded document's extraction failure at the URL", async () => {
    const { wrapper } = await openAdd("editor", {
      "POST /api/attachments/from-url": { status: 422, body: { code: "validation", fields: { file: "no readable content" } } },
    });
    await wrapper.find("[data-test=mode-url]").setValue(true);
    await wrapper.find("[data-test=url]").setValue("https://x.cz/r.pdf");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=field-url] [data-test=field-error]").text()).toContain("no readable content");
  });

  it("downloads from a URL", async () => {
    const replies = {
      "POST /api/attachments/from-url": (body: unknown) => ({ status: 201, body: saved("u1", { source: "url", origin_url: (body as { url: string }).url }) }),
      "GET /api/attachments/u1": { body: attachmentView("u1", { source: "url", origin_url: "https://x.cz/r.pdf" }) },
    };
    const { fn, wrapper, router } = await openAdd("editor", replies);
    await wrapper.find("[data-test=mode-url]").setValue(true);
    await wrapper.find("[data-test=url]").setValue(" https://x.cz/r.pdf ");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await arrive(router, "/attachments/u1");
    const post = fn.mock.calls.find(([url]) => url === "/api/attachments/from-url")!;
    expect(JSON.parse(String(post[1]?.body))).toEqual({ url: "https://x.cz/r.pdf" });
    expect(wrapper.find("[data-test=origin]").attributes("href")).toBe("https://x.cz/r.pdf");
  });

  it.each([
    [502, { code: "download_failed" }, "[data-test=add-error]", "could not be downloaded"],
    [422, { code: "validation", fields: { url: "not_allowed" } }, "[data-test=field-url] [data-test=field-error]", "not allowed"],
  ])("maps a %i download failure", async (status, body, selector, text) => {
    const { wrapper } = await openAdd("editor", { "POST /api/attachments/from-url": { status, body } });
    await wrapper.find("[data-test=mode-url]").setValue(true);
    await wrapper.find("[data-test=url]").setValue("https://x.cz/r.pdf");
    await wrapper.find("[data-test=add-submit]").trigger("click");
    await flushPromises();
    expect(wrapper.find(selector).text()).toContain(text);
  });
});
