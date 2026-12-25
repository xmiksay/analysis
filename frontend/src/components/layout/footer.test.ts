import { afterEach, describe, expect, it, vi } from "vitest";
import { baseCtx, mockApi, mountApp, spaceCtx } from "@/test/helpers";

const SHA = "11ee8b9c0ffee0123456789abcdef0123456789a";

describe("footer", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the deployed build on a space host, the commit linking to it on GitHub", async () => {
    mockApi({ "GET /api/digests": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/today", { ...spaceCtx("viewer"), build: { version: "0.7.1", commit: SHA, built_at: "2026-12-25" } });
    const footer = wrapper.find("footer[data-test=footer]");
    expect(footer.text().replace(/\s+/g, " ")).toBe("v0.7.1 · 11ee8b9 · 2026-12-25");
    const link = footer.find("a[data-test=commit]");
    expect(link.attributes("href")).toBe(`https://github.com/xmiksay/analysis/commit/${SHA}`);
    expect(link.attributes("rel")).toContain("noopener");
  });

  it("reads dev without a link for a local build, also on the base host", async () => {
    mockApi({ "GET /api/directory": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/", baseCtx());
    const footer = wrapper.find("[data-test=footer]");
    expect(footer.text().replace(/\s+/g, " ")).toBe("v0.7.1 · dev · dev");
    expect(footer.find("a").exists()).toBe(false);
  });

  it("is absent until the context carries a build", async () => {
    mockApi({ "GET /api/directory": { body: { items: [], total: 0 } } });
    const { kind } = baseCtx();
    const { wrapper } = await mountApp("/", { kind } as ReturnType<typeof baseCtx>);
    expect(wrapper.find("[data-test=footer]").exists()).toBe(false);
  });
});
