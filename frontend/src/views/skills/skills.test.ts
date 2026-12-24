import { afterEach, describe, expect, it, vi } from "vitest";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page } from "@/test/content";
import { arrive, confirmIn, fieldError, setMarkdown, submit } from "@/test/forms";

const AT = "2026-12-03T12:00:00Z";
const skill = (slug: string, body = "1. Read.\n2. **Write**.") => ({
  slug,
  name: `Skill ${slug}`,
  description: `When to use ${slug}`,
  body,
  version_id: "v1",
  author: { label: "Ada" },
  created_at: AT,
  updated_at: AT,
});
const summary = (slug: string) => {
  const { body: _, created_at: __, version_id: ___, author: ____, ...rest } = skill(slug);
  return rest;
};

describe("skills", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the skills and shows one rendered, read-only for a viewer", async () => {
    mockApi({ "GET /api/skills?limit=200": { body: page([summary("triage")]) }, "GET /api/skills/triage": { body: skill("triage") } });
    const { wrapper, router } = await mountApp("/skills", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=skill-triage]").text()).toContain("When to use triage");
    expect(wrapper.find("[data-test=new-skill]").exists()).toBe(false);
    await router.push("/skills/triage");
    await arrive(router, "/skills/triage");
    expect(wrapper.find("[data-test=body] strong").text()).toBe("Write");
    expect(wrapper.find("[data-test=actions]").exists()).toBe(false);
  });

  it("creates a skill", async () => {
    const put = vi.fn(() => ({ status: 201, body: skill("write-analysis") }));
    mockApi({
      "GET /api/skills/write-analysis": () =>
        put.mock.calls.length ? { body: skill("write-analysis") } : { status: 404, body: { code: "not_found" } },
      "PUT /api/skills/write-analysis": put,
    });
    const { wrapper, router } = await mountApp("/new/skill", spaceCtx("editor"));
    await wrapper.find("[data-test=name]").setValue("Write analysis");
    await wrapper.find("[data-test=description]").setValue("When writing an analysis");
    expect(wrapper.find("[data-test=field-description]").text()).toContain("(24/300)");
    await setMarkdown(wrapper, "body", "Steps.");
    await submit(wrapper, "skill-form");
    expect(put).toHaveBeenCalledWith({ name: "Write analysis", description: "When writing an analysis", body: "Steps." });
    await arrive(router, "/skills/write-analysis");
  });

  it("edits a skill and shows the limit error", async () => {
    mockApi({
      "GET /api/skills/s": { body: skill("s") },
      "PUT /api/skills/s": { status: 422, body: { code: "validation", fields: { description: "too_long" } } },
    });
    const { wrapper } = await mountApp("/skills/s/edit", spaceCtx("editor"));
    await wrapper.find("[data-test=description]").setValue("Other");
    await submit(wrapper, "skill-form");
    expect(fieldError(wrapper, "description")).toBe("The value is too long.");
  });

  it("deletes a skill after confirming", async () => {
    const fn = mockApi({
      "GET /api/skills/s": { body: skill("s") },
      "DELETE /api/skills/s": { status: 204 },
      "GET /api/skills?limit=200": { body: page([]) },
    });
    const { wrapper, router } = await mountApp("/skills/s", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=delete]");
    expect(calls(fn)).toContain("DELETE /api/skills/s");
    await arrive(router, "/skills");
  });
});
