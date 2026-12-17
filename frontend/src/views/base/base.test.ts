import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { setLocale } from "@/i18n";
import { BASE_URL, baseCtx, calls, mockApi, mountApp } from "@/test/helpers";

describe("base home", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("offers login when logged out, returning to the base host", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/", baseCtx(false));
    const href = wrapper.find("[data-test=login]").attributes("href");
    expect(href).toBe(`${BASE_URL}/api/auth/login?return_to=${encodeURIComponent(`${BASE_URL}/`)}`);
    expect(wrapper.find("[data-test=login-failed]").exists()).toBe(false);
    expect(fn).not.toHaveBeenCalled();
  });

  it("reports a failed login", async () => {
    const { wrapper } = await mountApp("/?login=failed", baseCtx(false));
    expect(wrapper.find("[data-test=login-failed]").text()).toBe("Login failed. Please try again.");
  });

  it("lists my spaces when logged in", async () => {
    mockApi({
      "GET /api/spaces": {
        body: [{ slug: "acme", name: "Acme", role: "owner", url: "http://acme.analysis.localhost:5173" }],
      },
    });
    const { wrapper } = await mountApp("/", baseCtx());
    expect(wrapper.find("[data-test=login]").exists()).toBe(false);
    const link = wrapper.find("[data-test=spaces] a");
    expect(link.text()).toBe("Acme");
    expect(link.attributes("href")).toBe("http://acme.analysis.localhost:5173");
    expect(wrapper.find("[data-test=spaces]").text()).toContain("owner");
  });

  it("says so when I have no spaces, in Czech", async () => {
    mockApi({ "GET /api/spaces": { body: [] } });
    const { wrapper } = await mountApp("/", baseCtx());
    setLocale("cs");
    await flushPromises();
    expect(wrapper.find("[data-test=no-spaces]").text()).toContain("Zatím nejste členem");
  });
});

describe("invite accept", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("asks a logged-out visitor to log in and come back", async () => {
    const { wrapper } = await mountApp("/invite/tok123", baseCtx(false));
    expect(wrapper.find("[data-test=accept]").exists()).toBe(false);
    const href = wrapper.find("[data-test=login]").attributes("href") ?? "";
    expect(href.startsWith(`${BASE_URL}/api/auth/login?return_to=`)).toBe(true);
    expect(decodeURIComponent(href.split("return_to=")[1] ?? "")).toBe(window.location.href);
  });

  it("accepts and links to the space", async () => {
    const fn = mockApi({
      "POST /api/invitations/tok123/accept": {
        body: { space: { slug: "acme", name: "Acme" }, role: "editor", url: "http://acme.analysis.localhost:5173" },
      },
    });
    const { wrapper } = await mountApp("/invite/tok123", baseCtx());
    expect(wrapper.find("[data-test=signed-in-as]").text()).toBe("Signed in as me@example.com");
    await wrapper.find("[data-test=accept]").trigger("click");
    await flushPromises();
    expect(calls(fn)).toEqual(["POST /api/invitations/tok123/accept"]);
    const done = wrapper.find("[data-test=accepted]");
    expect(done.text()).toContain("You joined Acme as editor.");
    expect(done.find("a").attributes("href")).toBe("http://acme.analysis.localhost:5173");
  });

  it("explains an unknown or expired invitation", async () => {
    mockApi({ "POST /api/invitations/gone/accept": { status: 404, body: { code: "not_found" } } });
    const { wrapper } = await mountApp("/invite/gone", baseCtx());
    await wrapper.find("[data-test=accept]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe(
      "This invitation is unknown, already used, expired or no longer valid.",
    );
  });
});
