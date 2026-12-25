import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { FeedTokenInfo } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";

const token: FeedTokenInfo = {
  id: "f-1",
  name: "reader",
  prefix: "ab12cd34",
  created_at: "2026-12-01T10:00:00Z",
  last_used_at: null,
  member: { id: "u-1", name: "Ada", email: "ada@acme.example" },
  mine: false,
};

describe("feed tokens", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is open to viewers, who see their own without a member column", async () => {
    mockApi({ "GET /api/feed-tokens": { body: [{ ...token, mine: true }] } });
    const { wrapper } = await mountApp("/feed-tokens", spaceCtx("viewer"));
    expect(wrapper.find("h1").text()).toBe("Feed tokens");
    const row = wrapper.find("[data-test=feed-token]");
    expect(row.text()).toContain("af_ab12cd34_…");
    expect(row.text()).toContain("never");
    expect(wrapper.find("[data-test=feed-token-member]").exists()).toBe(false);
  });

  it("names each member for an admin", async () => {
    mockApi({ "GET /api/feed-tokens": { body: [token, { ...token, id: "f-2", mine: true }] } });
    const { wrapper } = await mountApp("/feed-tokens", spaceCtx("admin"));
    const members = wrapper.findAll("[data-test=feed-token-member]").map((m) => m.text());
    expect(members).toEqual(["Ada", "you"]);
  });

  it("shows the feed addresses and the secret once", async () => {
    const urls = {
      atom: "https://acme.example/feeds/acme/digests.atom?token=af_ab12cd34_s3cret",
      widget: "https://acme.example/feeds/acme/widget.json?token=af_ab12cd34_s3cret",
    };
    const fn = mockApi({
      "GET /api/feed-tokens": { body: [] },
      "POST /api/feed-tokens": {
        status: 201,
        body: { token: { ...token, mine: true }, secret: "af_ab12cd34_s3cret", urls },
      },
    });
    const { wrapper } = await mountApp("/feed-tokens", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=feed-secret-dialog]").exists()).toBe(false);
    await wrapper.find("[data-test=feed-token-form] input").setValue("reader");
    await wrapper.find("[data-test=feed-token-form]").trigger("submit");
    await flushPromises();
    expect(calls(fn)).toContain("POST /api/feed-tokens");
    const dialog = wrapper.find("[data-test=feed-secret-dialog]");
    const shown = dialog.findAll("[data-test=secret]").map((s) => s.text());
    expect(shown).toEqual([urls.atom, urls.widget, "af_ab12cd34_s3cret"]);
    expect(wrapper.findAll("[data-test=feed-token]")).toHaveLength(1);
    await dialog.find("[data-test=close]").trigger("click");
    expect(wrapper.find("[data-test=feed-secret-dialog]").exists()).toBe(false);
    expect(wrapper.text()).not.toContain("s3cret");
  });

  it("revokes after confirmation", async () => {
    vi.stubGlobal("confirm", () => true);
    const fn = mockApi({ "GET /api/feed-tokens": { body: [token] }, "DELETE /api/feed-tokens/f-1": { status: 204 } });
    const { wrapper } = await mountApp("/feed-tokens", spaceCtx("admin"));
    await wrapper.find("[data-test=feed-token] button").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("DELETE /api/feed-tokens/f-1");
    expect(wrapper.find("[data-test=feed-token]").exists()).toBe(false);
  });
});
