import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, pageView, topic, version } from "@/test/content";
import { confirmIn } from "@/test/forms";

const TOPICS = page([topic("t")]);

/** An overview page (`p`) or the review (`null`) with versions v2 (current) and v1, and a restore of v1. */
function replies(p: string | null) {
  const base = p ? `/api/topics/t/overview/${p}` : "/api/topics/t/review";
  let restored = false;
  const restore = vi.fn(() => {
    restored = true;
    return { body: { ...pageView("t", p, { body: "old", version_id: "v3" }), warnings: [] } };
  });
  const list = vi.fn(() => ({
    body: restored ? page([version("v3", true), version("v2"), version("v1")]) : page([version("v2", true), version("v1")]),
  }));
  return {
    base,
    restore,
    list,
    mocks: {
      "GET /api/topics": { body: TOPICS },
      [`GET ${base}`]: { body: pageView("t", p, { body: "new" }) },
      [`GET ${base}/versions`]: list,
      [`GET ${base}/versions/v2`]: { body: { ...version("v2", true), body: "new\n" } },
      [`GET ${base}/versions/v1`]: { body: { ...version("v1"), body: "old\n" } },
      [`POST ${base}/versions/v1/restore`]: restore,
    },
  };
}

describe("restore a page or review version", () => {
  afterEach(() => vi.unstubAllGlobals());

  for (const [name, p, path] of [
    ["overview page", "p", "/topics/t/overview/p"],
    ["review", null, "/topics/t/review"],
  ] as const) {
    it(`restores an older ${name} version after confirming and reloads the history`, async () => {
      const r = replies(p);
      const fn = mockApi(r.mocks);
      const { wrapper } = await mountApp(path, spaceCtx("editor"));
      await wrapper.find("[data-test=version-v2] button").trigger("click");
      await flushPromises();
      expect(wrapper.find("[data-test=restore]").exists()).toBe(false);

      await wrapper.find("[data-test=version-v1] button").trigger("click");
      await flushPromises();
      await wrapper.find("[data-test=restore] [data-test=confirm-open]").trigger("click");
      expect(wrapper.find("[data-test=confirm-message]").text()).toContain("current one");
      await wrapper.find("[data-test=restore] [data-test=confirm-no]").trigger("click");
      expect(r.restore).not.toHaveBeenCalled();

      await confirmIn(wrapper, "[data-test=restore]");
      expect(calls(fn)).toContain(`POST ${r.base}/versions/v1/restore`);
      expect(r.list).toHaveBeenCalledTimes(2);
      expect(wrapper.findAll("[data-test^=version-]").map((v) => v.attributes("data-test"))).toEqual([
        "version-v3",
        "version-v2",
        "version-v1",
      ]);
      expect(wrapper.find("[data-test=version]").exists()).toBe(false);
      expect(wrapper.find("[data-test=body]").text()).toBe("old");

      // The formerly current v2 (its body cached while current) can be restored now.
      await wrapper.find("[data-test=version-v2] button").trigger("click");
      await flushPromises();
      expect(wrapper.find("[data-test=restore]").exists()).toBe(true);
    });
  }

  it("shows the restore's warnings like a save's", async () => {
    const r = replies("p");
    const warnings = [{ field: "body", code: "link_unknown", value: "/analyses/gone" }];
    mockApi({
      ...r.mocks,
      "POST /api/topics/t/overview/p/versions/v1/restore": { body: { ...pageView("t", "p", { body: "old", version_id: "v3" }), warnings } },
    });
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("editor"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    await confirmIn(wrapper, "[data-test=restore]");
    expect(wrapper.find("[data-test=save-notice]").text()).toContain("the link /analyses/gone points to no record");
  });

  it("offers no restore to a viewer", async () => {
    mockApi(replies("p").mocks);
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=version]").exists()).toBe(true);
    expect(wrapper.find("[data-test=restore]").exists()).toBe(false);
  });

  it("shows a failed restore", async () => {
    const r = replies("p");
    mockApi({ ...r.mocks, "POST /api/topics/t/overview/p/versions/v1/restore": { status: 403, body: { code: "forbidden" } } });
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("editor"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    await confirmIn(wrapper, "[data-test=restore]");
    expect(wrapper.find("[data-test=restore-error]").exists()).toBe(true);
    expect(wrapper.find("[data-test=version]").exists()).toBe(true);
  });
});
