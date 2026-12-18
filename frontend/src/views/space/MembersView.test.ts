import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { MemberInfo, Role } from "@/api/types";
import { goTo } from "@/navigate";
import { ME, calls, mockApi, pageCalls, mountApp, spaceCtx } from "@/test/helpers";

vi.mock("@/navigate", () => ({ goTo: vi.fn() }));

const member = (user_id: string, role: Role): MemberInfo => ({
  user_id,
  role,
  email: `${user_id}@example.com`,
  email_verified: user_id !== "u-ed",
  name: null,
  joined_at: "2026-12-01T10:00:00Z",
});

const MEMBERS = [member(ME.id, "admin"), member("u-owner", "owner"), member("u-ed", "editor")];

async function mountAs(role: Role, replies: Parameters<typeof mockApi>[0] = {}, managedByIdp = false) {
  const members = MEMBERS.map((m) => (m.user_id === ME.id ? { ...m, role } : m));
  const fn = mockApi({ "GET /api/members": { body: members }, ...replies });
  const { wrapper } = await mountApp("/members", spaceCtx(role, { managedByIdp }));
  return { wrapper, fn, row: (id: string) => wrapper.find(`[data-test=member-${id}]`) };
}

describe("members", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("gives a viewer read-only roles and only a leave button for themselves", async () => {
    const { wrapper, row } = await mountAs("viewer");
    expect(wrapper.findAll("select.input").filter((s) => s.element.closest("tr"))).toHaveLength(0);
    expect(wrapper.findAll("[data-test=remove]")).toHaveLength(0);
    expect(row(ME.id).find("[data-test=leave]").exists()).toBe(true);
    expect(row("u-ed").find("[data-test=role]").text()).toBe("editor");
  });

  it("marks e-mails the identity provider has not verified", async () => {
    const { row } = await mountAs("viewer");
    expect(row("u-ed").find("[data-test=unverified]").text()).toBe("unverified");
    expect(row("u-owner").find("[data-test=unverified]").exists()).toBe(false);
  });

  it("lets an admin manage non-owners up to admin, but not owners", async () => {
    const { row } = await mountAs("admin");
    const options = row("u-ed")
      .findAll("option")
      .map((o) => o.attributes("value"));
    expect(options).toEqual(["viewer", "editor", "admin"]);
    expect(row("u-ed").find("[data-test=remove]").exists()).toBe(true);
    expect(row("u-owner").find("select").exists()).toBe(false);
    expect(row("u-owner").find("[data-test=remove]").exists()).toBe(false);
  });

  it("lets an owner promote to owner and manage other owners", async () => {
    const { row } = await mountAs("owner");
    expect(row("u-ed").findAll("option").map((o) => o.attributes("value"))).toContain("owner");
    expect(row("u-owner").find("select").exists()).toBe(true);
    expect(row("u-owner").find("[data-test=remove]").exists()).toBe(true);
  });

  it("changes a role", async () => {
    const { row, fn } = await mountAs("admin", {
      "PUT /api/members/u-ed": (body) => ({ body: { ...member("u-ed", "editor"), ...(body as object) } }),
    });
    await row("u-ed").find("select").setValue("admin");
    await flushPromises();
    expect(calls(fn)).toContain("PUT /api/members/u-ed");
    expect((row("u-ed").find("select").element as HTMLSelectElement).value).toBe("admin");
  });

  it("explains last_owner when the last owner tries to leave", async () => {
    vi.stubGlobal("confirm", () => true);
    const { wrapper, row } = await mountAs("owner", {
      [`DELETE /api/members/${ME.id}`]: { status: 409, body: { code: "last_owner" } },
    });
    await row(ME.id).find("[data-test=leave]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe("The space must keep at least one owner.");
    expect(goTo).not.toHaveBeenCalled();
  });

  it("disables role changes and removal when the identity provider manages roles", async () => {
    const { wrapper, row } = await mountAs("owner", {}, true);
    expect(wrapper.find("[data-test=idp-note]").text()).toBe("Roles are managed by the identity provider.");
    expect(wrapper.findAll("tr select")).toHaveLength(0);
    expect(wrapper.findAll("[data-test=remove]")).toHaveLength(0);
    expect(row(ME.id).find("[data-test=leave]").exists()).toBe(false);
    expect(row("u-ed").find("[data-test=role]").text()).toBe("editor");
  });

  it("explains managed_by_idp from the server", async () => {
    const { wrapper, row } = await mountAs("admin", {
      "PUT /api/members/u-ed": { status: 409, body: { code: "managed_by_idp" } },
    });
    await row("u-ed").find("select").setValue("viewer");
    await flushPromises();
    expect(wrapper.find("[data-test=error]").text()).toBe("Roles are managed by the identity provider.");
  });

  it("reloads the space host after leaving", async () => {
    vi.stubGlobal("confirm", () => true);
    const { row } = await mountAs("editor", { [`DELETE /api/members/${ME.id}`]: { status: 204 } });
    await row(ME.id).find("[data-test=leave]").trigger("click");
    await flushPromises();
    expect(goTo).toHaveBeenCalledWith("/");
  });

  it("does nothing when the removal is not confirmed", async () => {
    vi.stubGlobal("confirm", () => false);
    const { row, fn } = await mountAs("admin");
    await row("u-ed").find("[data-test=remove]").trigger("click");
    expect(pageCalls(fn)).toEqual(["GET /api/members"]);
  });
});
