import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";
import { share, shareView } from "@/test/content";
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
});
