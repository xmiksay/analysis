import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, get } from "./client";

function mockFetch(impl: () => Promise<Response>) {
  vi.stubGlobal("fetch", vi.fn(impl));
}

const json = (status: number, body: unknown) =>
  Promise.resolve(new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));

describe("api client", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("returns the typed JSON body", async () => {
    mockFetch(() => json(200, { status: "ok" }));
    await expect(get("/api/health")).resolves.toEqual({ status: "ok" });
  });

  it("throws the error code of a JSON error body", async () => {
    mockFetch(() => json(503, { code: "unavailable" }));
    await expect(get("/api/health")).rejects.toMatchObject({ status: 503, code: "unavailable" });
  });

  it("falls back to a generic code for a non-JSON error", async () => {
    mockFetch(() => Promise.resolve(new Response("<html>Bad Gateway</html>", { status: 502 })));
    await expect(get("/api/health")).rejects.toMatchObject({ status: 502, code: "http_502" });
  });

  it("reports a network failure as status 0", async () => {
    mockFetch(() => Promise.reject(new TypeError("Failed to fetch")));
    const err = await get("/api/health").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 0, code: "network" });
  });
});
