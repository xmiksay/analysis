import { describe, expect, it } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import type { ConnectorKeyState, Role } from "@/api/types";
import { calls, mockApi, mountApp, pageCalls, spaceCtx, type Reply } from "@/test/helpers";
import { confirmIn } from "@/test/forms";

const URI = "/api/space/connector-keys";
const unset = (provider: string): ConnectorKeyState => ({ provider, set: false, last4: null, set_at: null, set_by: null });
const FRED: ConnectorKeyState = {
  provider: "fred",
  set: true,
  last4: "a1b2",
  set_at: "2026-12-25T10:00:00Z",
  set_by: { user_id: "u1", token_id: null, label: "Alice" },
};
const KEYS = [FRED, unset("arad"), unset("tiingo"), unset("twelvedata")];

/** The settings page of `role` on `?tab=connectors`. */
async function open(role: Role, replies: Record<string, Reply | ((body: unknown) => Reply)> = {}) {
  const fn = mockApi({ "GET /api/space/settings": { body: {} }, [`GET ${URI}`]: { body: KEYS }, ...replies });
  const { wrapper } = await mountApp("/settings?tab=connectors", spaceCtx(role));
  return { wrapper, fn };
}

const row = (w: VueWrapper, provider: string) => w.find(`[data-test=key-${provider}]`);

describe("settings: connector keys", () => {
  it("opens on the tab the link asks for and shows each provider's state, never a key", async () => {
    const { wrapper, fn } = await open("admin");
    expect(pageCalls(fn)).toEqual([`GET ${URI}`]);
    expect(row(wrapper, "fred").find("[data-test=key-state]").text()).toMatch(/^Key …a1b2 · .+ · Alice$/);
    expect(row(wrapper, "tiingo").find("[data-test=key-state]").text()).toBe("No key");
    const input = row(wrapper, "fred").find("[data-test=key-input]");
    expect(input.attributes("type")).toBe("password");
    expect((input.element as HTMLInputElement).value).toBe("");
    expect(row(wrapper, "fred").find("[data-test=key-remove]").exists()).toBe(true);
    expect(row(wrapper, "tiingo").find("[data-test=key-remove]").exists()).toBe(false);
    expect(row(wrapper, "tiingo").find("[data-test=key-save]").attributes("disabled")).toBeDefined();
  });

  it("gives an owner the same tab", async () => {
    const { wrapper } = await open("owner");
    expect(wrapper.find("[data-test=connector-keys]").exists()).toBe(true);
  });

  it("keeps the tab in the query and follows it", async () => {
    mockApi({ [`GET ${URI}`]: { body: KEYS } });
    const { wrapper, router } = await mountApp("/settings", spaceCtx("admin"));
    await wrapper.find("[data-test=tab-connectors]").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe("/settings?tab=connectors");
    await router.push("/settings");
    await flushPromises();
    expect(wrapper.find("[data-test=rename-form]").exists()).toBe(true);
    await router.push("/settings?tab=connectors");
    await flushPromises();
    expect(wrapper.find("[data-test=connector-keys]").exists()).toBe(true);
  });

  it("saves a typed key, clears the input and says how many series sync now", async () => {
    const sent: unknown[] = [];
    const { wrapper } = await open("admin", {
      [`PUT ${URI}/tiingo`]: (body) => {
        sent.push(body);
        return { body: { key: { ...FRED, provider: "tiingo", last4: "9999" }, series_due: 2 } };
      },
    });
    const r = row(wrapper, "tiingo");
    await r.find("[data-test=key-input]").setValue("  tiingo-key-9999 ");
    await r.trigger("submit");
    await flushPromises();
    expect(sent).toEqual([{ key: "tiingo-key-9999" }]);
    expect((r.find("[data-test=key-input]").element as HTMLInputElement).value).toBe("");
    expect(r.find("[data-test=key-state]").text()).toContain("Key …9999");
    expect(r.find("[data-test=notice]").text()).toBe("Saved. Series waiting for this key: 2; they sync within a minute.");
  });

  it("shows a refused key next to its provider", async () => {
    const { wrapper } = await open("admin", {
      [`PUT ${URI}/arad`]: { status: 422, body: { code: "validation", fields: { key: "too_short" } } },
    });
    const r = row(wrapper, "arad");
    await r.find("[data-test=key-input]").setValue("short");
    await r.trigger("submit");
    await flushPromises();
    expect(r.find("[data-test=error]").text()).toBe("The value is too short.");
    expect(row(wrapper, "fred").find("[data-test=error]").exists()).toBe(false);
  });

  it("deletes a key only after confirming, then shows it unset", async () => {
    const { wrapper, fn } = await open("admin", { [`DELETE ${URI}/fred`]: { status: 204 } });
    await row(wrapper, "fred").find("[data-test=confirm-open]").trigger("click");
    await row(wrapper, "fred").find("[data-test=confirm-no]").trigger("click");
    await flushPromises();
    expect(calls(fn)).not.toContain(`DELETE ${URI}/fred`);
    await confirmIn(wrapper, "[data-test=key-fred]");
    expect(pageCalls(fn)).toEqual([`GET ${URI}`, `DELETE ${URI}/fred`]);
    expect(row(wrapper, "fred").find("[data-test=key-remove]").exists()).toBe(false);
    expect(row(wrapper, "fred").find("[data-test=key-state]").text()).toBe("No key");
    expect(row(wrapper, "fred").find("[data-test=notice]").text()).toBe("Key deleted.");
  });

  it("is not reachable by an editor", async () => {
    const { fn } = await open("editor");
    expect(calls(fn)).not.toContain(`GET ${URI}`);
  });
});
