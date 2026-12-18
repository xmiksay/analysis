import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { baseOrigin } from "@/host";
import { goTo } from "@/navigate";
import { SETTINGS } from "@/test/settings";
import { mockApi, mountApp, pageCalls, spaceCtx } from "@/test/helpers";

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

  it("hides deletion and the owner tabs from admins, without loading the owner settings", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/settings", spaceCtx("admin"));
    expect(wrapper.find("[data-test=delete-form]").exists()).toBe(false);
    expect(wrapper.find("[data-test=tabs]").exists()).toBe(false);
    expect(pageCalls(fn)).toEqual([]);
  });

  it("gives owners the general, authentication, e-mail and access tabs", async () => {
    mockApi({ "GET /api/space/settings": { body: SETTINGS } });
    const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
    expect(wrapper.findAll("[data-test=tabs] button").map((b) => b.text())).toEqual([
      "General",
      "Authentication",
      "E-mail",
      "Access",
    ]);
    expect(wrapper.find("[data-test=rename-form]").exists()).toBe(true);
  });

  it("enables deletion only once the slug is typed, then leaves for the base host", async () => {
    const fn = mockApi({ "GET /api/space/settings": { body: SETTINGS }, "DELETE /api/space": { status: 204 } });
    const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
    const button = wrapper.find("[data-test=delete]");
    expect(button.attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=confirm-slug]").setValue("acm");
    expect(button.attributes("disabled")).toBeDefined();
    await wrapper.find("[data-test=confirm-slug]").setValue("acme");
    expect(button.attributes("disabled")).toBeUndefined();
    await wrapper.find("[data-test=delete-form]").trigger("submit");
    await flushPromises();
    expect(pageCalls(fn)).toEqual(["GET /api/space/settings", "DELETE /api/space"]);
    expect(fn.mock.calls.find(([, init]) => init?.method === "DELETE")?.[1]?.body).toBe(JSON.stringify({ slug: "acme" }));
    expect(goTo).toHaveBeenCalledWith(baseOrigin(window.location));
  });

  it("shows a slug mismatch from the server", async () => {
    mockApi({
      "GET /api/space/settings": { body: SETTINGS },
      "DELETE /api/space": { status: 422, body: { code: "validation", fields: { slug: "mismatch" } } },
    });
    const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
    await wrapper.find("[data-test=confirm-slug]").setValue("acme");
    await wrapper.find("[data-test=delete-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=delete-form]").text()).toContain("The slug does not match.");
    expect(goTo).not.toHaveBeenCalled();
  });
});
