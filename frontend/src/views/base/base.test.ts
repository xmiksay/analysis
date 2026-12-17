import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { setLocale } from "@/i18n";
import { baseCtx, mockApi, mountApp } from "@/test/helpers";

describe("base landing page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is static: no login, no API call, and points to the space subdomain", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/", baseCtx());
    expect(wrapper.find("h1").text()).toBe("Analysis");
    expect(wrapper.find("[data-test=open-space]").text()).toBe(
      `Open your space at <your-space>.${window.location.host}.`,
    );
    expect(wrapper.find("[data-test=login]").exists()).toBe(false);
    expect(wrapper.find("[data-test=user]").exists()).toBe(false);
    expect(fn).not.toHaveBeenCalled();
  });

  it("speaks Czech", async () => {
    const { wrapper } = await mountApp("/", baseCtx());
    setLocale("cs");
    await flushPromises();
    expect(wrapper.find("[data-test=open-space]").text()).toContain("Svůj prostor otevřete na adrese");
  });
});
