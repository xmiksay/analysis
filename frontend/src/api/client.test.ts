import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, get } from "./client";

function mockFetch(impl: () => Promise<Response>) {
  const fn = vi.fn(impl);
  vi.stubGlobal("fetch", fn);
  return fn;
}

/** Headers of the single fetch call made through `fn`. */
function sentHeaders(fn: ReturnType<typeof mockFetch>): Headers {
  const init = fn.mock.calls[0] as unknown as [string, RequestInit];
  return new Headers(init[1].headers);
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

  it("sends Accept: application/json by default", async () => {
    const fn = mockFetch(() => json(200, { status: "ok" }));
    await get("/api/health");
    expect(sentHeaders(fn).get("Accept")).toBe("application/json");
  });

  it.each([
    ["a Headers instance", new Headers({ "X-Trace": "1" })],
    ["a [name, value][] array", [["X-Trace", "1"]] as [string, string][]],
    ["a plain object", { "X-Trace": "1" }],
  ])("keeps caller headers given as %s", async (_kind, headers) => {
    const fn = mockFetch(() => json(200, { status: "ok" }));
    await get("/api/health", { headers });
    const sent = sentHeaders(fn);
    expect(sent.get("X-Trace")).toBe("1");
    expect(sent.get("Accept")).toBe("application/json");
  });

  it("keeps a caller's own Accept", async () => {
    const fn = mockFetch(() => json(200, { status: "ok" }));
    await get("/api/health", { headers: new Headers({ Accept: "application/problem+json" }) });
    expect(sentHeaders(fn).get("Accept")).toBe("application/problem+json");
  });
});
