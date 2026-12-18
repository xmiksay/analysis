import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { mockApi, pageCalls, mountApp, spaceCtx } from "@/test/helpers";

const ACCEPTED = {
  space: { slug: "acme", name: "Acme", managed_by_idp: false, mcp_remove_tools: false, mcp_output_schemas: false },
  role: "editor",
  url: "http://acme.analysis.localhost:5173",
};

describe("invite accept on the space host", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("asks a logged-out visitor to log in and come back to the invitation", async () => {
    const { wrapper } = await mountApp("/invite/tok", spaceCtx(null, { loggedIn: false }));
    expect(wrapper.find("[data-test=no-access]").exists()).toBe(false);
    expect(wrapper.find("[data-test=accept]").exists()).toBe(false);
    expect(wrapper.find("[data-test=login]").attributes("href")).toBe("/api/auth/login?return_to=%2Finvite%2Ftok");
  });

  it("lets a signed-in non-member accept, then shows the member UI", async () => {
    const fn = mockApi({
      "POST /api/invitations/tok123/accept": { body: ACCEPTED },
      "GET /api/context": { body: spaceCtx("editor") },
    });
    const { wrapper } = await mountApp("/invite/tok123", spaceCtx(null));
    expect(wrapper.find("[data-test=nav]").exists()).toBe(false);
    expect(wrapper.find("[data-test=signed-in-as]").text()).toBe("Signed in as me@example.com");
    await wrapper.find("[data-test=accept]").trigger("click");
    await flushPromises();
    expect(pageCalls(fn)).toEqual(["POST /api/invitations/tok123/accept", "GET /api/context"]);
    const done = wrapper.find("[data-test=accepted]");
    expect(done.text()).toContain("You joined Acme as editor.");
    expect(done.find("a").attributes("href")).toBe("/");
    expect(wrapper.find("[data-test=nav]").exists()).toBe(true);
  });

  it("explains an unknown or expired invitation", async () => {
    mockApi({ "POST /api/invitations/gone/accept": { status: 404, body: { code: "not_found" } } });
    const { wrapper } = await mountApp("/invite/gone", spaceCtx(null));
    await wrapper.find("[data-test=accept]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe(
      "This invitation is unknown, already used, expired or no longer valid.",
    );
  });

  it("explains that the identity provider manages the roles", async () => {
    mockApi({ "POST /api/invitations/tok/accept": { status: 409, body: { code: "managed_by_idp" } } });
    const { wrapper } = await mountApp("/invite/tok", spaceCtx(null));
    await wrapper.find("[data-test=accept]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe("Roles are managed by the identity provider.");
  });
});
