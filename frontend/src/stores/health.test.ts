import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useHealthStore } from "./health";

function respond(status: number, body: unknown) {
  vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify(body), { status }))));
}

describe("health store", () => {
  beforeEach(() => setActivePinia(createPinia()));
  afterEach(() => vi.unstubAllGlobals());

  it("starts loading", () => {
    expect(useHealthStore().state).toBe("loading");
  });

  it("is ok when the API is healthy", async () => {
    respond(200, { status: "ok" });
    const store = useHealthStore();
    await store.check();
    expect(store.state).toBe("ok");
  });

  it("is unavailable when the database is down", async () => {
    respond(503, { code: "unavailable" });
    const store = useHealthStore();
    await store.check();
    expect(store.state).toBe("unavailable");
  });

  it("is error when the API is unreachable", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("offline"))));
    const store = useHealthStore();
    await store.check();
    expect(store.state).toBe("error");
  });
});
