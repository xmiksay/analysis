import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { share, shareView } from "@/test/content";
import { useSharesStore } from "@/stores/shares";
import { confirmIn } from "@/test/forms";

const LIST = "GET /api/shares";

describe("shares page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is in a viewer's space menu", async () => {
    mockApi({ "GET /api/analyses": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/analyses", spaceCtx("viewer"));
    const links = wrapper.findAll("[data-test=space-menu] a").map((a) => [a.text(), a.attributes("href")]);
    expect(links).toContainEqual(["Shares", "/shares"]);
  });

  it("lists every share with its record, kind, link, creation, expiry and last use", async () => {
    const fn = mockApi({
      [LIST]: {
        body: {
          items: [
            share("s1", { title: "Analysis a", last_used_at: "2026-12-10T08:00:00Z", expires_at: "2099-01-01T00:00:00Z" }),
            share("s2", { kind: "news", key: "n1", title: "News n1", origin_path: "/news/n1", expires_at: "2020-01-01T00:00:00Z" }),
            share("s3", { kind: "overview_page", key: "t/p", title: "Page p", origin_path: "/topics/t/overview/p" }),
          ],
          total: 3,
        },
      },
    });
    const { wrapper } = await mountApp("/shares", spaceCtx("viewer"));
    expect(pageCalls(fn)).toEqual(["GET /api/shares?offset=0&limit=50"]);
    expect(wrapper.find("h1").text()).toBe("Shares");
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 3");
    const s1 = wrapper.find("[data-test=share-s1]");
    expect(s1.find("[data-test=origin]").attributes("href")).toBe("/analyses/a");
    expect(s1.find("[data-test=kind]").text()).toBe("analysis");
    expect(s1.find("[data-test=url]").attributes("href")).toBe("https://analysis.example/s/tok-s1");
    expect(s1.find("[data-test=expires]").exists()).toBe(true);
    expect(s1.find("[data-test=last-used]").text()).not.toBe("not yet");
    expect(s1.find("[data-test=copy-link]").exists()).toBe(true);
    const s2 = wrapper.find("[data-test=share-s2]");
    expect(s2.find("[data-test=origin]").attributes("href")).toBe("/news/n1");
    expect(s2.find("[data-test=kind]").text()).toBe("news item");
    expect(s2.find("[data-test=expired]").text()).toBe("expired");
    expect(s2.find("[data-test=last-used]").text()).toBe("not yet");
    expect(wrapper.find("[data-test=share-s3] [data-test=never]").text()).toBe("never");
  });

  it("revokes, refreshes and changes the expiry of a row", async () => {
    const puts: unknown[] = [];
    const fn = mockApi({
      [LIST]: { body: { items: [share("s1"), share("s2")], total: 2 } },
      "DELETE /api/shares/s1": { status: 204 },
      "POST /api/shares/s2/refresh": { body: { share: shareView("s2", { snapshot_at: "2026-12-19T10:00:00Z" }), warnings: [] } },
      "PUT /api/shares/s2": (body) => {
        puts.push(body);
        return { body: shareView("s2", { expires_at: "2099-01-01T00:00:00Z" }) };
      },
    });
    const { wrapper } = await mountApp("/shares", spaceCtx("viewer"));
    await confirmIn(wrapper, "[data-test=share-s1] [data-test=revoke]");
    expect(pageCalls(fn)).toContain("DELETE /api/shares/s1");
    expect(wrapper.find("[data-test=share-s1]").exists()).toBe(false);
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 1");

    await confirmIn(wrapper, "[data-test=share-s2] [data-test=refresh]");
    expect(wrapper.find("[data-test=share-s2] [data-test=refreshed]").exists()).toBe(true);
    expect(wrapper.find("[data-test=share-s2] [data-test=share-warnings]").exists()).toBe(false);

    await wrapper.find("[data-test=share-s2] [data-test=change-expiry]").trigger("click");
    await wrapper.find("[data-test=share-s2] [data-test=expiry-choice]").setValue("7");
    await wrapper.find("[data-test=share-s2] [data-test=expiry-form]").trigger("submit");
    await flushPromises();
    expect(puts).toHaveLength(1);
    expect(wrapper.find("[data-test=share-s2] [data-test=expires]").exists()).toBe(true);
  });

  it("says when there are none, and shows a load error", async () => {
    mockApi({ [LIST]: { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/shares", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=none]").exists()).toBe(true);
    vi.unstubAllGlobals();
    mockApi({ [LIST]: { status: 500, body: { code: "internal" } } });
    const again = await mountApp("/shares", spaceCtx("viewer"));
    expect(again.wrapper.find("[data-test=error]").exists()).toBe(true);
  });

  it("says it is loading until the first page arrives", async () => {
    let answer: (r: { body: unknown }) => void = () => {};
    mockApi({ [LIST]: () => new Promise((resolve) => (answer = resolve)) });
    const { wrapper } = await mountApp("/shares", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=loading]").text()).toBe("Loading…");
    expect(wrapper.find("[data-test=share-table]").exists()).toBe(false);
    expect(wrapper.find("[data-test=none]").exists()).toBe(false);
    answer({ body: { items: [share("s1")], total: 1 } });
    await flushPromises();
    expect(wrapper.find("[data-test=loading]").exists()).toBe(false);
    expect(wrapper.find("[data-test=share-s1]").exists()).toBe(true);
  });

  it("loads more, and keeps the total and 'load more' right across creates and revokes", async () => {
    const first = Array.from({ length: 50 }, (_, i) => share(`a${i}`));
    const rows = (w: { findAll: (s: string) => { element: Element }[] }) =>
      w.findAll("[data-test^=share-]").filter((r) => r.element.tagName === "TR").length;
    const fn = mockApi({
      [LIST]: { body: { items: first, total: 52 } },
      // Read after the revoke: the space has 51 links, the next page starts at the 50th.
      "GET /api/shares?offset=49&limit=50": { body: { items: [share("b0"), share("b1")], total: 51 } },
      "DELETE /api/shares/a0": { status: 204 },
      "DELETE /api/shares/b1": { status: 204 },
      "POST /api/shares": { status: 201, body: { share: shareView("new"), warnings: [] } },
    });
    const { wrapper } = await mountApp("/shares", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 52");
    expect(wrapper.find("[data-test=more]").exists()).toBe(true);

    await confirmIn(wrapper, "[data-test=share-a0] [data-test=revoke]");
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 51");
    expect(rows(wrapper)).toBe(49);
    expect(wrapper.find("[data-test=more]").exists()).toBe(true);

    await wrapper.find("[data-test=more]").trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toContain("GET /api/shares?offset=49&limit=50");
    expect(rows(wrapper)).toBe(51);
    expect(wrapper.find("[data-test=share-b1]").exists()).toBe(true);
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);

    // A link created elsewhere (a record's share dialog) heads the list and counts; nothing more to load.
    await useSharesStore().create("analysis", "a", null);
    await flushPromises();
    expect(wrapper.findAll("tbody tr")[0]!.attributes("data-test")).toBe("share-new");
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 52");
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);

    await confirmIn(wrapper, "[data-test=share-b1] [data-test=revoke]");
    expect(wrapper.find("[data-test=total]").text()).toBe("Total: 51");
    expect(rows(wrapper)).toBe(51);
    expect(wrapper.find("[data-test=more]").exists()).toBe(false);
  });
});
