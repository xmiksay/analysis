import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { goTo } from "@/navigate";
import { BASE_URL, calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";

vi.mock("@/navigate", () => ({ goTo: vi.fn() }));

describe("settings", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("renames the space and updates the header", async () => {
    mockApi({ "PUT /api/space": (body) => ({ body: { slug: "acme", ...(body as object) } }) });
    const { wrapper } = await mountApp("/settings", spaceCtx("admin"));
    await wrapper.find("[data-test=rename-form] input").setValue("Acme Corp");
    await wrapper.find("[data-test=rename-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=title]").text()).toBe("Acme Corp");
    expect(wrapper.text()).toContain("Saved.");
  });

  it("hides deletion from admins", async () => {
    const { wrapper } = await mountApp("/settings", spaceCtx("admin"));
    expect(wrapper.find("[data-test=delete-form]").exists()).toBe(false);
  });

  it("enables deletion only once the slug is typed, then leaves for the base host", async () => {
    const fn = mockApi({ "DELETE /api/space": { status: 204 } });
    const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
    const button = wrapper.find("[data-test=delete]");
    expect(button.attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=confirm-slug]").setValue("acm");
    expect(button.attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=confirm-slug]").setValue("acme");
    expect(button.attributes("disabled")).toBeUndefined();
    await wrapper.find("[data-test=delete-form]").trigger("submit");
    await flushPromises();
    expect(calls(fn)).toEqual(["DELETE /api/space"]);
    expect(fn.mock.calls[0]?.[1]?.body).toBe(JSON.stringify({ slug: "acme" }));
    expect(goTo).toHaveBeenCalledWith(BASE_URL);
  });

  it("shows a slug mismatch from the server", async () => {
    mockApi({ "DELETE /api/space": { status: 422, body: { code: "validation", fields: { slug: "mismatch" } } } });
    const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
    await wrapper.find("[data-test=confirm-slug]").setValue("acme");
    await wrapper.find("[data-test=delete-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=delete-form]").text()).toContain("The slug does not match.");
    expect(goTo).not.toHaveBeenCalled();
  });
});
