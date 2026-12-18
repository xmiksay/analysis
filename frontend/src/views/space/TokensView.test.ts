import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { TokenInfo } from "@/api/types";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";

const token: TokenInfo = {
  id: "t-1",
  name: "agent",
  role: "editor",
  prefix: "ab12",
  created_at: "2026-12-01T10:00:00Z",
  last_used_at: null,
  created_by: { id: "u-1", name: "Ada", email: "ada@acme.example", last_login_at: "2026-12-10T08:00:00Z" },
};

describe("API tokens", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("never offers owner, even to an owner", async () => {
    mockApi({ "GET /api/tokens": { body: [] } });
    const { wrapper } = await mountApp("/tokens", spaceCtx("owner"));
    const roles = wrapper.findAll("[data-test=token-form] option").map((o) => o.attributes("value"));
    expect(roles).toEqual(["viewer", "editor", "admin"]);
  });

  it("lists tokens by prefix with last use", async () => {
    mockApi({ "GET /api/tokens": { body: [token] } });
    const { wrapper } = await mountApp("/tokens", spaceCtx("admin"));
    const row = wrapper.find("[data-test=token]");
    expect(row.text()).toContain("an_ab12_…");
    expect(row.text()).toContain("never");
  });

  it("names the creator and their last login, or a deleted user", async () => {
    mockApi({ "GET /api/tokens": { body: [token, { ...token, id: "t-2", created_by: null }] } });
    const { wrapper } = await mountApp("/tokens", spaceCtx("admin"));
    const creators = wrapper.findAll("[data-test=token-creator]").map((c) => c.text());
    expect(creators).toHaveLength(2);
    expect(creators[0]).toContain("Ada");
    expect(creators[0]).toContain("last login");
    expect(creators[1]).toBe("deleted user");
  });

  it("shows the secret once with the MCP hint", async () => {
    mockApi({
      "GET /api/tokens": { body: [] },
      "POST /api/tokens": { status: 201, body: { token: { ...token, id: "t-2" }, secret: "an_ab12_s3cret" } },
    });
    const { wrapper } = await mountApp("/tokens", spaceCtx("admin"));
    expect(wrapper.find("[data-test=secret-dialog]").exists()).toBe(false);
    await wrapper.find("[data-test=token-form] input").setValue("agent");
    await wrapper.find("[data-test=token-form]").trigger("submit");
    await flushPromises();
    const dialog = wrapper.find("[data-test=secret-dialog]");
    expect(dialog.find("[data-test=secret]").text()).toBe("an_ab12_s3cret");
    expect(dialog.find("[data-test=mcp-url]").text()).toBe(`${window.location.origin}/api/mcp`);
    expect(dialog.find("[data-test=mcp-command]").text()).toBe(
      `claude mcp add --transport http analysis ${window.location.origin}/api/mcp \\\n  --header "Authorization: Bearer an_ab12_s3cret"`,
    );
    await dialog.find("[data-test=close]").trigger("click");
    expect(wrapper.find("[data-test=secret-dialog]").exists()).toBe(false);
    expect(wrapper.text()).not.toContain("an_ab12_s3cret");
  });

  it("revokes after confirmation", async () => {
    vi.stubGlobal("confirm", () => true);
    const fn = mockApi({ "GET /api/tokens": { body: [token] }, "DELETE /api/tokens/t-1": { status: 204 } });
    const { wrapper } = await mountApp("/tokens", spaceCtx("admin"));
    await wrapper.find("[data-test=token] button").trigger("click");
    await flushPromises();
    expect(calls(fn)).toContain("DELETE /api/tokens/t-1");
    expect(wrapper.find("[data-test=token]").exists()).toBe(false);
  });

  it("shows how to connect MCP with the token placeholder on the page", async () => {
    mockApi({ "GET /api/tokens": { body: [] } });
    const { wrapper } = await mountApp("/tokens", spaceCtx("admin"));
    const connect = wrapper.find("[data-test=mcp-connect]");
    expect(connect.find("[data-test=mcp-url]").text()).toBe(`${window.location.origin}/api/mcp`);
    expect(connect.find("[data-test=mcp-command]").text()).toBe(
      `claude mcp add --transport http analysis ${window.location.origin}/api/mcp \\\n  --header "Authorization: Bearer an_…"`,
    );
    expect(connect.findAll("button").map((b) => b.text())).toEqual(["Copy", "Copy"]);
  });
});
