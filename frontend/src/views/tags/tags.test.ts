import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, tag } from "@/test/content";
import { confirmIn, fieldError, submit } from "@/test/forms";

const TAGS = page([{ ...tag("eu", "#aa0000"), description: "Use for **EU** policy." }, tag("usa")]);

describe("tags page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists the tags with their colors for a viewer, without edit actions", async () => {
    mockApi({ "GET /api/tags": { body: TAGS } });
    const { wrapper } = await mountApp("/tags", spaceCtx("viewer"));
    const eu = wrapper.find("[data-test=tag-eu]");
    expect(eu.find("span").attributes("style")).toContain("background-color: rgb(170, 0, 0)");
    expect(eu.find("strong").text()).toBe("EU");
    expect(wrapper.find("[data-test=new-tag]").exists()).toBe(false);
    expect(wrapper.find("[data-test=tag-actions]").exists()).toBe(false);
  });

  it("creates a tag with a color", async () => {
    const put = vi.fn(() => ({ status: 201, body: tag("energy", "#00ff00") }));
    mockApi({ "GET /api/tags": { body: TAGS }, "PUT /api/tags/energy": put });
    const { wrapper } = await mountApp("/tags", spaceCtx("editor"));
    await wrapper.find("[data-test=new-tag]").trigger("click");
    await wrapper.find("[data-test=name]").setValue("Energy");
    expect(wrapper.find<HTMLInputElement>("[data-test=slug]").element.value).toBe("energy");
    await wrapper.find("[data-test=color]").setValue("#00ff00");
    await wrapper.find("[data-test=description]").setValue("Power markets.");
    await submit(wrapper, "tag-form");
    expect(put).toHaveBeenCalledWith({ name: "Energy", description: "Power markets.", color: "#00ff00" });
    expect(wrapper.find("[data-test=tag-form]").exists()).toBe(false);
    expect(wrapper.find("[data-test=tag-energy]").exists()).toBe(true);
  });

  it("edits a tag: only the changed fields; errors next to them", async () => {
    const put = vi.fn(() => ({ status: 422, body: { code: "validation", fields: { name: "too_long" } } }));
    mockApi({ "GET /api/tags": { body: TAGS }, "PUT /api/tags/eu": put });
    const { wrapper } = await mountApp("/tags", spaceCtx("editor"));
    await wrapper.find("[data-test=tag-eu] [data-test=edit]").trigger("click");
    expect(wrapper.find("[data-test=slug]").exists()).toBe(false);
    await wrapper.find("[data-test=name]").setValue("x".repeat(10));
    await wrapper.find("[data-test=description]").setValue("");
    await submit(wrapper, "tag-form");
    expect(put).toHaveBeenCalledWith({ name: "xxxxxxxxxx", description: null });
    expect(fieldError(wrapper, "name")).toBe("The value is too long.");
  });

  it("asks before cancelling a changed tag, and saves nothing unchanged", async () => {
    const fn = mockApi({ "GET /api/tags": { body: TAGS } });
    const { wrapper } = await mountApp("/tags", spaceCtx("editor"));
    await wrapper.find("[data-test=tag-eu] [data-test=edit]").trigger("click");
    await submit(wrapper, "tag-form");
    expect(calls(fn).filter((c) => c.startsWith("PUT"))).toEqual([]);
    expect(wrapper.find("[data-test=tag-form]").exists()).toBe(false);

    await wrapper.find("[data-test=tag-eu] [data-test=edit]").trigger("click");
    await wrapper.find("[data-test=cancel]").trigger("click");
    expect(wrapper.find("[data-test=tag-form]").exists()).toBe(false);

    await wrapper.find("[data-test=tag-eu] [data-test=edit]").trigger("click");
    await wrapper.find("[data-test=name]").setValue("Europe");
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    await wrapper.find("[data-test=cancel]").trigger("click");
    expect(confirm).toHaveBeenCalledWith("You have unsaved changes. Leave anyway?");
    expect(wrapper.find("[data-test=tag-form]").exists()).toBe(true);
    confirm.mockReturnValue(true);
    await wrapper.find("[data-test=cancel]").trigger("click");
    expect(wrapper.find("[data-test=tag-form]").exists()).toBe(false);
  });

  it("deletes a tag after confirming", async () => {
    const fn = mockApi({ "GET /api/tags": { body: TAGS }, "DELETE /api/tags/usa": { status: 204 } });
    const { wrapper } = await mountApp("/tags", spaceCtx("editor"));
    await confirmIn(wrapper, "[data-test=tag-usa]");
    await flushPromises();
    expect(calls(fn)).toContain("DELETE /api/tags/usa");
    expect(wrapper.find("[data-test=tag-usa]").exists()).toBe(false);
  });
});
