import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { goTo } from "@/navigate";
import { calls, mockApi, spaceCtx } from "@/test/helpers";
import { useContextStore } from "./context";

vi.mock("@/navigate", () => ({ goTo: vi.fn() }));

describe("context store", () => {
  beforeEach(() => setActivePinia(createPinia()));
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("loads the space context and answers role checks", async () => {
    mockApi({ "GET /api/context": { body: spaceCtx("admin") } });
    const store = useContextStore();
    await store.load();
    expect(store.isSpace).toBe(true);
    expect(store.isBase).toBe(false);
    expect(store.space?.slug).toBe("acme");
    expect(store.can("editor")).toBe(true);
    expect(store.can("admin")).toBe(true);
    expect(store.can("owner")).toBe(false);
  });

  it("grants nothing to a non-member", async () => {
    mockApi({ "GET /api/context": { body: spaceCtx(null) } });
    const store = useContextStore();
    await store.load();
    expect(store.space).toBeNull();
    expect(store.can("viewer")).toBe(false);
  });

  it("flags a failed boot", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("offline"))));
    const store = useContextStore();
    await store.load();
    expect(store.failed).toBe(true);
  });

  it("builds the login URL on this host with an encoded path to return to", () => {
    expect(useContextStore().loginUrl("/members?x=1")).toBe("/api/auth/login?return_to=%2Fmembers%3Fx%3D1");
  });

  it("reports whether the identity provider manages the roles", async () => {
    mockApi({ "GET /api/context": { body: spaceCtx("admin", { managedByIdp: true }) } });
    const store = useContextStore();
    await store.load();
    expect(store.managedByIdp).toBe(true);
  });

  it("logs out and reloads this host", async () => {
    const fn = mockApi({ "GET /api/context": { body: spaceCtx("viewer") }, "POST /api/auth/logout": { status: 204 } });
    const store = useContextStore();
    await store.load();
    await store.logout();
    expect(calls(fn)).toContain("POST /api/auth/logout");
    expect(goTo).toHaveBeenCalledWith("/");
  });
});
