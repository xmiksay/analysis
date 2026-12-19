import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import { calls, mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { analysisView, newsView, page, pageView, share, shareView, topic, topicDetail, version } from "@/test/content";
import { confirmIn } from "@/test/forms";

const DAY = 86_400_000;
const REPLIES = { "GET /api/analyses/a": { body: analysisView("a", { title: "Analysis a" }) } };

async function openDialog(wrapper: VueWrapper): Promise<void> {
  await wrapper.find("[data-test=share-actions] [data-test=share]").trigger("click");
  await flushPromises();
}

describe("share dialog", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is offered to a viewer, apart from the edit actions, and lists the record's links", async () => {
    const fn = mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([share("s1", { expires_at: "2099-01-01T00:00:00Z", last_used_at: "2026-12-10T08:00:00Z" })]) },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
    expect(wrapper.find("[data-test=share-dialog]").exists()).toBe(false);
    await openDialog(wrapper);
    expect(calls(fn)).toContain("GET /api/shares?kind=analysis&key=a&limit=200");
    const dialog = wrapper.find("[data-test=share-dialog]");
    expect(dialog.find("h2").text()).toBe("Share “Analysis a”");
    const row = dialog.find("[data-test=record-share-s1]");
    expect(row.find("a").attributes("href")).toBe("https://analysis.example/s/tok-s1");
    expect(row.find("[data-test=expires]").exists()).toBe(true);
    expect(row.text()).toContain("Last opened");
    // The default expiry is 30 days.
    expect((dialog.find("[data-test=expiry-choice]").element as HTMLSelectElement).value).toBe("30");
    await dialog.find("[data-test=share-close]").trigger("click");
    expect(wrapper.find("[data-test=share-dialog]").exists()).toBe(false);
  });

  it("creates a link expiring in 30 days, shows it with a copy button and the warnings in words", async () => {
    let sent: { expires_at?: string | null } = {};
    const fn = mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([]) },
      "POST /api/shares": (body) => {
        sent = body as typeof sent;
        return {
          status: 201,
          body: {
            share: shareView("s2", { expires_at: sent.expires_at }),
            warnings: [{ code: "image_external", value: "https://cdn.example/x.png" }],
          },
        };
      },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    expect(wrapper.find("[data-test=no-shares]").exists()).toBe(true);
    const before = Date.now();
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(pageCalls(fn)).toContain("POST /api/shares");
    expect(sent).toMatchObject({ kind: "analysis", key: "a" });
    const at = new Date(sent.expires_at!).getTime();
    expect(at).toBeGreaterThanOrEqual(before + 30 * DAY);
    expect(at).toBeLessThan(Date.now() + 30 * DAY + 1000);
    const created = wrapper.find("[data-test=share-created]");
    expect((created.find("[data-test=share-url]").element as HTMLInputElement).value).toBe("https://analysis.example/s/tok-s2");
    expect(created.find("[data-test=copy-created]").exists()).toBe(true);
    expect(created.find("[data-test=share-warning]").text()).toBe(
      "An image from another website cannot be shown on the public page: https://cdn.example/x.png",
    );
    // The new link heads the record's list, with its actions.
    expect(wrapper.find("[data-test=record-share-s2] [data-test=revoke]").exists()).toBe(true);
  });

  it("creates a link that never expires, and one valid through a custom day", async () => {
    const bodies: unknown[] = [];
    mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([]) },
      "POST /api/shares": (body) => {
        bodies.push(body);
        return { status: 201, body: { share: shareView(`n${bodies.length}`), warnings: [] } };
      },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=expiry-choice]").setValue("never");
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    await wrapper.find("[data-test=share-form] [data-test=expiry-choice]").setValue("custom");
    // No day yet: nothing to send.
    expect(wrapper.find("[data-test=share-create]").attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=share-form] [data-test=expiry-day]").setValue("2099-03-31");
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(bodies).toEqual([
      { kind: "analysis", key: "a", expires_at: null },
      { kind: "analysis", key: "a", expires_at: new Date(2099, 2, 31, 23, 59, 59).toISOString() },
    ]);
  });

  it("closes on Esc and on the × button", async () => {
    mockApi({ ...REPLIES, "GET /api/shares": { body: page([]) } });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=share-dialog]").trigger("cancel");
    expect(wrapper.find("[data-test=share-dialog]").exists()).toBe(false);
    expect(wrapper.find("[data-test=share]").attributes("aria-expanded")).toBe("false");
    await openDialog(wrapper);
    await wrapper.find("[data-test=share-close]").trigger("click");
    expect(wrapper.find("[data-test=share-dialog]").exists()).toBe(false);
  });

  it("keeps a link created while the record's list was still loading", async () => {
    let answer: (r: { body: unknown }) => void = () => {};
    mockApi({
      ...REPLIES,
      "GET /api/shares": () => new Promise((resolve) => (answer = resolve)),
      "POST /api/shares": { status: 201, body: { share: shareView("s2"), warnings: [] } },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=share-created]").exists()).toBe(true);
    // The list was read before the create committed: it does not have the new link.
    answer({ body: page([share("s1")]) });
    await flushPromises();
    expect((wrapper.find("[data-test=share-url]").element as HTMLInputElement).value).toBe("https://analysis.example/s/tok-s2");
    const rows = wrapper.findAll("[data-test^=record-share-]").map((r) => r.attributes("data-test"));
    expect(rows).toEqual(["record-share-s2", "record-share-s1"]);
  });

  it("refuses a custom day that has passed since the dialog opened", async () => {
    const fn = mockApi({ ...REPLIES, "GET /api/shares": { body: page([]) } });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=expiry-choice]").setValue("custom");
    await wrapper.find("[data-test=expiry-day]").setValue("2020-01-01");
    expect(wrapper.find("[data-test=share-create]").attributes("disabled")).toBeUndefined();
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(pageCalls(fn)).not.toContain("POST /api/shares");
    expect(wrapper.find("[data-test=create-error]").text()).toBe("Pick an expiry in the future.");
  });

  it("names each link's buttons after its record and creation, and announces new tabs", async () => {
    mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([share("s1")]) },
      "POST /api/shares": { status: 201, body: { share: shareView("s2"), warnings: [] } },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    const row = wrapper.find("[data-test=record-share-s1]");
    const buttons = [
      row.find("[data-test=copy-link]"),
      row.find("[data-test=refresh] [data-test=confirm-open]"),
      row.find("[data-test=change-expiry]"),
      row.find("[data-test=revoke] [data-test=confirm-open]"),
    ];
    const ids = new Set(buttons.map((b) => b.attributes("aria-describedby")));
    expect(ids.size).toBe(1);
    const [id] = [...ids];
    expect(row.find(`[id="${id}"]`).text()).toMatch(/^Analysis a, created /);
    expect(row.find("a").text()).toContain("(opens in a new tab)");
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=open-created] .sr-only").text()).toBe("(opens in a new tab)");
  });

  it("starts an expiry change from the link's current expiry", async () => {
    mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([share("s1", { expires_at: new Date(2099, 2, 31, 23, 59, 59).toISOString() }), share("s2")]) },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    const value = (sel: string) => (wrapper.find(sel).element as HTMLInputElement).value;
    await wrapper.find("[data-test=record-share-s1] [data-test=change-expiry]").trigger("click");
    expect(value("[data-test=record-share-s1] [data-test=expiry-choice]")).toBe("custom");
    expect(value("[data-test=record-share-s1] [data-test=expiry-day]")).toBe("2099-03-31");
    await wrapper.find("[data-test=record-share-s2] [data-test=change-expiry]").trigger("click");
    expect(value("[data-test=record-share-s2] [data-test=expiry-choice]")).toBe("never");
  });

  it("shows a refused create's reason", async () => {
    mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([]) },
      "POST /api/shares": { status: 422, body: { code: "too_many_shares" } },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=create-error]").text()).toBe("The space already has the maximum of 1000 public links: revoke some first.");
  });

  it("shows the created link even when the record's links could not load", async () => {
    mockApi({
      ...REPLIES,
      "GET /api/shares": { status: 500, body: { code: "internal" } },
      "POST /api/shares": { status: 201, body: { share: shareView("s3"), warnings: [] } },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await wrapper.find("[data-test=share-form]").trigger("submit");
    await flushPromises();
    expect((wrapper.find("[data-test=share-url]").element as HTMLInputElement).value).toBe("https://analysis.example/s/tok-s3");
  });

  it("refreshes a link after confirming, changes its expiry and revokes it", async () => {
    const puts: unknown[] = [];
    const fn = mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([share("s1")]) },
      "POST /api/shares/s1/refresh": { body: { share: shareView("s1"), warnings: [{ code: "image_unavailable", value: "/api/media/k" }] } },
      "PUT /api/shares/s1": (body) => {
        puts.push(body);
        return { body: shareView("s1", { expires_at: null }) };
      },
      "DELETE /api/shares/s1": { status: 204 },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    const row = "[data-test=record-share-s1]";
    expect(wrapper.find(`${row} [data-test=refresh] [data-test=confirm-message]`).exists()).toBe(false);
    await wrapper.find(`${row} [data-test=refresh] [data-test=confirm-open]`).trigger("click");
    expect(wrapper.find(`${row} [data-test=confirm-message]`).text()).toBe(
      "Replace the shared copy of “Analysis a” with its current version? The link stays the same.",
    );
    await wrapper.find(`${row} [data-test=confirm-yes]`).trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toContain("POST /api/shares/s1/refresh");
    expect(wrapper.find(`${row} [data-test=refreshed]`).exists()).toBe(true);
    expect(wrapper.find(`${row} [data-test=share-warning]`).text()).toBe("An image could not be read: /api/media/k");

    await wrapper.find(`${row} [data-test=change-expiry]`).trigger("click");
    await wrapper.find(`${row} [data-test=expiry-form] [data-test=expiry-choice]`).setValue("never");
    await wrapper.find(`${row} [data-test=expiry-form]`).trigger("submit");
    await flushPromises();
    expect(puts).toEqual([{ expires_at: null }]);
    expect(wrapper.find(`${row} [data-test=expiry-form]`).exists()).toBe(false);

    await confirmIn(wrapper, `${row} [data-test=revoke]`);
    expect(pageCalls(fn)).toContain("DELETE /api/shares/s1");
    expect(wrapper.find(row).exists()).toBe(false);
    expect(wrapper.find("[data-test=no-shares]").exists()).toBe(true);
  });

  it("explains a refresh of a deleted record", async () => {
    mockApi({
      ...REPLIES,
      "GET /api/shares": { body: page([share("s1")]) },
      "POST /api/shares/s1/refresh": { status: 409, body: { code: "origin_gone" } },
    });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await openDialog(wrapper);
    await confirmIn(wrapper, "[data-test=record-share-s1] [data-test=refresh]");
    expect(wrapper.find("[data-test=record-share-s1] [data-test=share-error]").text()).toBe(
      "The record was deleted: the link keeps its last copy until you revoke it.",
    );
  });
});

describe("PDF export", () => {
  const created: Blob[] = [];
  const saved: string[] = [];

  beforeEach(() => {
    created.length = 0;
    saved.length = 0;
    URL.createObjectURL = vi.fn((b: Blob) => {
      created.push(b);
      return "blob:pdf";
    });
    URL.revokeObjectURL = vi.fn();
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      saved.push(`${this.href} ${this.download}`);
    });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const CASES: [string, Record<string, { body: unknown }>, string, string][] = [
    ["/analyses/a", REPLIES, "/api/export/pdf?kind=analysis&key=a", "Analysis a.pdf"],
    ["/news/n1", { "GET /api/news/n1": { body: newsView("n1", { title: "News n1" }) } }, "/api/export/pdf?kind=news&key=n1", "News n1.pdf"],
    [
      "/topics/t/overview/p",
      { "GET /api/topics/t/overview/p": { body: pageView("t", "p", { title: "Page p" }) }, "GET /api/topics/t/overview/p/versions": { body: page([version("v1", true)]) } },
      "/api/export/pdf?kind=overview_page&key=t%2Fp",
      "Page p.pdf",
    ],
    [
      "/topics/t/review",
      {
        "GET /api/topics": { body: page([topic("t")]) },
        "GET /api/topics/t": { body: topicDetail("t") },
        "GET /api/topics/t/review": { body: pageView("t", null) },
        "GET /api/topics/t/review/versions": { body: page([version("v1", true)]) },
      },
      "/api/export/pdf?kind=review&key=t",
      "Review: T.pdf",
    ],
  ];

  it.each(CASES)("downloads %s as a PDF", async (path, replies, url, name) => {
    const fn = mockApi({ ...replies, [`GET ${url}`]: { body: null } });
    const { wrapper } = await mountApp(path, spaceCtx("viewer"));
    await wrapper.find("[data-test=export-pdf]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain(`GET ${url}`);
    expect(created).toHaveLength(1);
    // Without a Content-Disposition the file is named after the title.
    expect(saved).toEqual([`blob:pdf ${name}`]);
    expect(wrapper.find("[data-test=export-error]").exists()).toBe(false);
  });

  it("explains an unavailable PDF service", async () => {
    mockApi({ ...REPLIES, "GET /api/export/pdf": { status: 503, body: { code: "pdf_unavailable" } } });
    const { wrapper } = await mountApp("/analyses/a", spaceCtx("viewer"));
    await wrapper.find("[data-test=export-pdf]").trigger("click");
    await flushPromises();
    expect(saved).toEqual([]);
    expect(wrapper.find("[data-test=export-error]").text()).toBe(
      "PDF export is unavailable right now (the PDF service is not set up, busy or failing). Please try again later.",
    );
  });
});
