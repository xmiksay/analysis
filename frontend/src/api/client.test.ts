import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, dispositionName, download, get, send, sendForm, sendStatus, upsert } from "./client";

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

  it("posts a multipart form without a JSON type (the browser sets the boundary), with the status", async () => {
    const fn = mockFetch(() => json(201, { id: "a1" }));
    const form = new FormData();
    form.append("title", "T");
    await expect(sendForm("/api/attachments", form)).resolves.toMatchObject({ status: 201, body: { id: "a1" } });
    const [url, init] = fn.mock.calls[0] as unknown as [string, RequestInit];
    expect([url, init.method, init.body]).toEqual(["/api/attachments", "POST", form]);
    expect(sentHeaders(fn).has("Content-Type")).toBe(false);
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

  it("passes an upload's signal to fetch and reports its abort as `aborted`, not a network failure", async () => {
    const fn = vi.fn((_url: string, init?: RequestInit) => {
      const signal = init!.signal!;
      return new Promise<Response>((_, reject) => signal.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError"))));
    });
    vi.stubGlobal("fetch", fn);
    const controller = new AbortController();
    const sent = sendForm("/api/attachments", new FormData(), controller.signal).catch((e: unknown) => e);
    controller.abort();
    expect(await sent).toMatchObject({ status: 0, code: "aborted" });
    expect(fn.mock.calls[0]![1]!.signal).toBe(controller.signal);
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

describe("api client mutations", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("sends a JSON body and returns the 201 body", async () => {
    const created = { token: { id: "t1" }, secret: "an_x_y" };
    const fn = mockFetch(() => json(201, created));
    await expect(send("post", "/api/tokens", { body: { name: "ci", role: "editor" } })).resolves.toEqual(created);
    const [url, init] = fn.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/tokens");
    expect(init.method).toBe("POST");
    expect(init.body).toBe(JSON.stringify({ name: "ci", role: "editor" }));
    expect(sentHeaders(fn).get("Content-Type")).toBe("application/json");
  });

  it("tells a 201 from a 200 with sendStatus", async () => {
    mockFetch(() => json(201, { slug: "x" }));
    await expect(sendStatus("put", "/api/tags/{slug}", { params: { slug: "x" }, body: {} })).resolves.toEqual({
      status: 201,
      body: { slug: "x" },
    });
    mockFetch(() => json(200, { slug: "x" }));
    expect((await sendStatus("put", "/api/tags/{slug}", { params: { slug: "x" }, body: {} })).status).toBe(200);
  });

  it("reads an upsert's 201 as created", async () => {
    mockFetch(() => json(201, { slug: "x" }));
    await expect(upsert("put", "/api/tags/{slug}", { params: { slug: "x" }, body: {} })).resolves.toEqual({
      saved: { slug: "x" },
      created: true,
    });
    mockFetch(() => json(200, { slug: "x" }));
    expect((await upsert("put", "/api/tags/{slug}", { params: { slug: "x" }, body: {} })).created).toBe(false);
  });

  it("fills and encodes path placeholders", async () => {
    const fn = mockFetch(() => json(200, { user_id: "a/b", role: "admin" }));
    await send("put", "/api/members/{user_id}", { params: { user_id: "a/b" }, body: { role: "admin" } });
    expect((fn.mock.calls[0] as unknown as [string])[0]).toBe("/api/members/a%2Fb");
  });

  it("returns undefined for 204 and sends no Content-Type without a body", async () => {
    const fn = mockFetch(() => Promise.resolve(new Response(null, { status: 204 })));
    await expect(send("post", "/api/auth/logout")).resolves.toBeUndefined();
    expect(sentHeaders(fn).has("Content-Type")).toBe(false);
  });

  it("exposes the validation fields of a 422", async () => {
    mockFetch(() => json(422, { code: "validation", fields: { slug: "mismatch" } }));
    const err = await send("delete", "/api/space", { body: { slug: "nope" } }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 422, code: "validation", fields: { slug: "mismatch" } });
  });

  it("has no fields for other errors", async () => {
    mockFetch(() => json(409, { code: "last_owner" }));
    await expect(send("delete", "/api/members/{user_id}", { params: { user_id: "u" } })).rejects.toMatchObject({
      code: "last_owner",
      fields: {},
    });
  });

  it("downloads a file with the server's name, its query in the URL", async () => {
    const fn = mockFetch(() =>
      Promise.resolve(
        new Response("%PDF-1.7", {
          status: 200,
          headers: { "Content-Type": "application/pdf", "Content-Disposition": `attachment; filename="Q3 _.pdf"; filename*=UTF-8''Q3%20%C4%8D.pdf` },
        }),
      ),
    );
    const { blob, filename } = await download("/api/export/pdf", { query: { kind: "analysis", key: "q3" } });
    expect(filename).toBe("Q3 č.pdf");
    expect(await blob.text()).toBe("%PDF-1.7");
    expect((fn.mock.calls[0] as unknown as [string])[0]).toBe("/api/export/pdf?kind=analysis&key=q3");
    expect(sentHeaders(fn).get("Accept")).toBe("*/*");
  });

  it("throws a download's JSON error code", async () => {
    mockFetch(() => json(503, { code: "pdf_unavailable" }));
    await expect(download("/api/export/pdf", { query: { kind: "news", key: "n1" } })).rejects.toMatchObject({ status: 503, code: "pdf_unavailable" });
  });

  it("reads a Content-Disposition file name", () => {
    expect(dispositionName(null)).toBeNull();
    expect(dispositionName('attachment; filename="a.pdf"')).toBe("a.pdf");
    expect(dispositionName("attachment; filename=\"a_.pdf\"; filename*=UTF-8''%E2%82%AC.pdf")).toBe("€.pdf");
    // A malformed escape falls back to the ASCII name.
    expect(dispositionName("attachment; filename=\"x.pdf\"; filename*=UTF-8''%E2%8.pdf")).toBe("x.pdf");
    expect(dispositionName("inline")).toBeNull();
    expect(dispositionName("attachment; filename=plain.pdf")).toBe("plain.pdf");
    expect(dispositionName('attachment; filename="a \\"q\\".pdf"')).toBe('a "q".pdf');
  });

  it("never reads a parameter out of a quoted file name", () => {
    expect(dispositionName("attachment; filename=\"x filename*=UTF-8''evil.html; y.pdf\"")).toBe("x filename*=UTF-8''evil.html; y.pdf");
    expect(dispositionName('attachment; filename="a; filename=evil.html"')).toBe("a; filename=evil.html");
    // The exact name still wins when it is a real parameter after the quoted one.
    expect(dispositionName("attachment; filename=\"x; filename*=UTF-8''evil\"; filename*=UTF-8''ok.pdf")).toBe("ok.pdf");
    // A malformed parameter ends the parse: nothing after it is trusted.
    expect(dispositionName("attachment; bad param=\"x; filename=evil.html\"")).toBeNull();
  });
});
