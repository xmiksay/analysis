import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { InvitationInfo } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";

const pending: InvitationInfo = {
  id: "i-1",
  email: "old@example.com",
  role: "viewer",
  created_at: "2026-12-01T10:00:00Z",
  expires_at: "2026-12-08T10:00:00Z",
};

describe("invitations", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("offers roles up to the admin's own", async () => {
    mockApi({ "GET /api/invitations": { body: [] } });
    const { wrapper } = await mountApp("/invitations", spaceCtx("admin"));
    const roles = wrapper.findAll("[data-test=invite-form] option").map((o) => o.attributes("value"));
    expect(roles).toEqual(["viewer", "editor", "admin"]);
  });

  it("shows the link once after creating an invitation", async () => {
    const fn = mockApi({
      "GET /api/invitations": { body: [pending] },
      "POST /api/invitations": (body) => ({
        status: 201,
        body: { invitation: { ...pending, id: "i-2", ...(body as object) }, url: "http://x/invite/secret" },
      }),
    });
    const { wrapper } = await mountApp("/invitations", spaceCtx("owner"));
    expect(wrapper.find("[data-test=invite-link]").exists()).toBe(false);
    await wrapper.find("[data-test=invite-form] input").setValue("new@example.com");
    await wrapper.find("[data-test=invite-form] select").setValue("editor");
    await wrapper.find("[data-test=invite-form]").trigger("submit");
    await flushPromises();
    expect(calls(fn)).toContain("POST /api/invitations");
    expect(fn.mock.calls.at(-1)?.[1]?.body).toBe(JSON.stringify({ email: "new@example.com", role: "editor" }));
    expect(wrapper.find("[data-test=invite-link] [data-test=secret]").text()).toBe("http://x/invite/secret");
    expect(wrapper.text()).toContain("new@example.com");
    expect(wrapper.text()).toContain("old@example.com");
  });

  it("hides creation but keeps the list and revoke when the identity provider manages roles", async () => {
    mockApi({ "GET /api/invitations": { body: [pending] } });
    const { wrapper } = await mountApp("/invitations", spaceCtx("owner", { managedByIdp: true }));
    expect(wrapper.find("[data-test=invite-form]").exists()).toBe(false);
    expect(wrapper.find("[data-test=idp-note]").text()).toBe("Roles are managed by the identity provider.");
    expect(wrapper.text()).toContain("old@example.com");
    expect(wrapper.find("li button").text()).toBe("Revoke");
  });

  it("revokes a pending invitation", async () => {
    const fn = mockApi({ "GET /api/invitations": { body: [pending] }, "DELETE /api/invitations/i-1": { status: 204 } });
    const { wrapper } = await mountApp("/invitations", spaceCtx("admin"));
    await wrapper.find("li button").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("DELETE /api/invitations/i-1");
    expect(wrapper.text()).toContain("No pending invitations.");
  });
});
