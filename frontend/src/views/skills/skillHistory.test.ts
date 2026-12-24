import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page } from "@/test/content";
import { confirmIn } from "@/test/forms";

const AT = "2026-12-03T12:00:00Z";
const skill = (o: Record<string, unknown> = {}) => ({
  slug: "s",
  name: "Triage 2",
  description: "When",
  body: "Read.\n",
  version_id: "v2",
  author: { label: "Ada" },
  created_at: AT,
  updated_at: AT,
  ...o,
});
const version = (id: string, name: string, current = false) => ({ id, name, current, author: { label: `author ${id}` }, created_at: AT });
const text = (id: string, name: string, current = false) => ({ ...version(id, name, current), description: "When", body: "Read.\n" });

function mocks() {
  let restored = false;
  const restore = vi.fn(() => {
    restored = true;
    return { body: skill({ name: "Triage", version_id: "v3", author: { label: "Bob" } }) };
  });
  const list = vi.fn(() => ({
    body: restored
      ? page([version("v3", "Triage", true), version("v2", "Triage 2"), version("v1", "Triage")])
      : page([version("v2", "Triage 2", true), version("v1", "Triage")]),
  }));
  return {
    restore,
    list,
    replies: {
      "GET /api/skills/s": { body: skill() },
      "GET /api/skills/s/versions": list,
      "GET /api/skills/s/versions/v2": { body: text("v2", "Triage 2", true) },
      "GET /api/skills/s/versions/v1": { body: text("v1", "Triage") },
      "POST /api/skills/s/versions/v1/restore": restore,
    },
  };
}

describe("skill history", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the versions and diffs the whole text, the name included", async () => {
    mockApi(mocks().replies);
    const { wrapper } = await mountApp("/skills/s", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=author]").text()).toBe("Ada");
    const items = wrapper.findAll("[data-test^=version-]");
    expect(items.map((v) => v.attributes("data-test"))).toEqual(["version-v2", "version-v1"]);
    expect(items[0]!.text()).toContain("current");
    await wrapper.find("[data-test=version-v2] button").trigger("click");
    await flushPromises();
    const lines = wrapper.findAll("[data-test=diff] [data-kind]").map((l) => [l.attributes("data-kind"), l.text()]);
    expect(lines.filter(([kind]) => kind !== "same")).toEqual([
      ["del", "- Triage"],
      ["add", "+ Triage 2"],
    ]);
    await wrapper.find("[data-test=show-rendered]").trigger("click");
    expect(wrapper.find("[data-test=version]").text()).toContain("Triage 2");
    expect(wrapper.find("[data-test=restore]").exists()).toBe(false);
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=restore]").exists()).toBe(false);
  });

  it("restores a version for an editor after confirming", async () => {
    const m = mocks();
    const fn = mockApi(m.replies);
    const { wrapper } = await mountApp("/skills/s", spaceCtx("editor"));
    await wrapper.find("[data-test=version-v1] button").trigger("click");
    await flushPromises();
    await confirmIn(wrapper, "[data-test=restore]");
    expect(calls(fn)).toContain("POST /api/skills/s/versions/v1/restore");
    expect(m.list).toHaveBeenCalledTimes(2);
    expect(wrapper.findAll("[data-test^=version-]")).toHaveLength(3);
    expect(wrapper.find("[data-test=heading]").text()).toBe("Triage");
    expect(wrapper.find("[data-test=author]").text()).toBe("Bob");
  });
});
