import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { setLocale } from "@/i18n";
import { baseCtx, calls, mockApi, mountApp } from "@/test/helpers";

describe("base landing page", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("has no login, points to the space subdomain and loads only the public directory", async () => {
    const fn = mockApi({ "GET /api/directory": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/", baseCtx());
    expect(wrapper.find("h1").text()).toBe("Analysis");
    expect(wrapper.find("[data-test=open-space]").text()).toBe(
      `Open your space at <your-space>.${window.location.host}.`,
    );
    expect(wrapper.find("[data-test=login]").exists()).toBe(false);
    expect(wrapper.find("[data-test=user]").exists()).toBe(false);
    expect(calls(fn)).toEqual(["GET /api/directory"]);
    expect(wrapper.find("[data-test=directory]").exists()).toBe(false);
  });

  it("lists the public spaces, each linking to its server-rendered pages", async () => {
    mockApi({
      "GET /api/directory": {
        body: {
          items: [
            { slug: "open", name: "Open Lab", description: "Energy markets", url: "http://analysis.localhost/p/open/" },
            { slug: "quiet", name: "Quiet", description: "", url: "http://analysis.localhost/p/quiet/" },
          ],
          total: 2,
        },
      },
    });
    const { wrapper } = await mountApp("/", baseCtx());
    const open = wrapper.find("[data-test=public-open]");
    expect(open.find("a").attributes("href")).toBe("http://analysis.localhost/p/open/");
    expect(open.text()).toContain("Open Lab");
    expect(open.text()).toContain("Energy markets");
    expect(wrapper.find("[data-test=public-quiet] p").exists()).toBe(false);
    // The landing page itself stays.
    expect(wrapper.find("[data-test=open-space]").exists()).toBe(true);
  });

  it("keeps the landing page when the directory fails", async () => {
    mockApi({ "GET /api/directory": { status: 503, body: { code: "unavailable" } } });
    const { wrapper } = await mountApp("/", baseCtx());
    expect(wrapper.find("[data-test=open-space]").exists()).toBe(true);
    expect(wrapper.find("[data-test=directory]").exists()).toBe(false);
  });

  it("speaks Czech", async () => {
    const { wrapper } = await mountApp("/", baseCtx());
    setLocale("cs");
    await flushPromises();
    expect(wrapper.find("[data-test=open-space]").text()).toContain("Svůj prostor otevřete na adrese");
  });
});
