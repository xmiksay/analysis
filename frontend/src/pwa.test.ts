import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MANIFEST, setupPwa } from "@/pwa";
import offlineSource from "../public/offline.html?raw";
import swSource from "../public/sw.js?raw";

describe("setupPwa", () => {
  const register = vi.fn(() => Promise.resolve());
  beforeEach(() => {
    document.head.innerHTML = "";
    register.mockClear();
    Object.defineProperty(navigator, "serviceWorker", { value: { register }, configurable: true });
  });

  it("links the manifest with the session and registers the worker for a member", () => {
    setupPwa({ name: "Acme" }, true);
    const link = document.head.querySelector<HTMLLinkElement>("link[rel=manifest]");
    expect(link?.getAttribute("href")).toBe(MANIFEST);
    expect(link?.getAttribute("crossorigin")).toBe("use-credentials");
    expect(document.head.querySelector("meta[name=apple-mobile-web-app-title]")?.getAttribute("content")).toBe("Acme");
    expect(register).toHaveBeenCalledWith("/sw.js", { scope: "/" });
  });

  it("does nothing without a space (base host, visitor, outsider)", () => {
    setupPwa(null, true);
    expect(document.head.children).toHaveLength(0);
    expect(register).not.toHaveBeenCalled();
  });

  it("registers no worker in the dev server", () => {
    setupPwa({ name: "Acme" }, false);
    expect(document.head.querySelector("link[rel=manifest]")).not.toBeNull();
    expect(register).not.toHaveBeenCalled();
  });
});

type Handler = (event: unknown) => void;

/** Runs `public/sw.js` against a fake worker scope; `online: false` makes the network fail. */
function worker({ online = true } = {}) {
  const handlers: Record<string, Handler> = {};
  const offlinePage = new Response("offline");
  const cache = { add: vi.fn(() => Promise.resolve()) };
  const caches = {
    open: vi.fn(() => Promise.resolve(cache)),
    keys: vi.fn(() => Promise.resolve(["analysis-offline-v0", "analysis-offline-v1"])),
    delete: vi.fn(() => Promise.resolve(true)),
    match: vi.fn(() => Promise.resolve(offlinePage)),
  };
  const network = new Response("page");
  const fetch = vi.fn(() => (online ? Promise.resolve(network) : Promise.reject(new TypeError("offline"))));
  const self = {
    location: { origin: "https://acme.analysis.test" },
    addEventListener: (type: string, fn: Handler) => (handlers[type] = fn),
    skipWaiting: vi.fn(() => Promise.resolve()),
    clients: { claim: vi.fn(() => Promise.resolve()) },
    registration: { navigationPreload: { enable: vi.fn(() => Promise.resolve()) } },
  };
  // The worker's `Request` resolves relative URLs against its origin; Node's does not.
  const Request = class {
    constructor(
      readonly url: string,
      readonly init: RequestInit,
    ) {}
  };
  new Function("self", "caches", "fetch", "Request", swSource)(self, caches, fetch, Request);

  /** The response the worker gives a request, `undefined`: left to the browser. */
  async function respond(
    path: string,
    { mode = "navigate", method = "GET", origin = self.location.origin, preload = undefined as Response | undefined } = {},
  ) {
    let answer: Promise<Response> | undefined;
    const preloadResponse = Promise.resolve(preload);
    handlers.fetch!({ request: { mode, method, url: `${origin}${path}` }, preloadResponse, respondWith: (r: Promise<Response>) => (answer = r) });
    return answer && (await answer);
  }
  return { handlers, cache, caches, self, fetch, respond, network, offlinePage };
}

describe("service worker", () => {
  afterEach(() => vi.restoreAllMocks());

  it("caches the offline page on install and drops older caches on activate", async () => {
    const w = worker();
    let done: Promise<unknown> = Promise.resolve();
    w.handlers.install!({ waitUntil: (p: Promise<unknown>) => (done = p) });
    await done;
    expect(w.cache.add.mock.calls).toEqual([[{ url: "/offline.html", init: { cache: "reload" } }]]);
    expect(w.self.skipWaiting).toHaveBeenCalled();

    w.handlers.activate!({ waitUntil: (p: Promise<unknown>) => (done = p) });
    await done;
    expect(w.caches.delete.mock.calls).toEqual([["analysis-offline-v0"]]);
    expect(w.self.registration.navigationPreload.enable).toHaveBeenCalled();
    expect(w.self.clients.claim).toHaveBeenCalled();
  });

  it("renames its cache whenever the offline page changes", async () => {
    // An installed worker caches offline.html once; only a changed sw.js installs it again. A new page hash
    // here: bump `CACHE` in public/sw.js, then this pair.
    const pages: Record<string, string> = { "analysis-offline-v1": "9c63ed9c8daaa8dfb0331ffbf80edf306cfe590403299504f2beb87307625f13" };
    const name = /const CACHE = "([^"]+)"/.exec(swSource)?.[1] ?? "";
    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(offlineSource));
    const hex = [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
    expect(hex).toBe(pages[name]);
  });

  it("serves the SPA's navigations from the network, the offline page without one", async () => {
    const online = worker();
    expect(await online.respond("/today")).toBe(online.network);
    // `/feeds` alone is the SPA's feeds page, `/invite/…` an SPA route too.
    expect(await online.respond("/feeds")).toBe(online.network);
    expect(await online.respond("/invite/abc")).toBe(online.network);
    expect(online.caches.match).not.toHaveBeenCalled();
    const offline = worker({ online: false });
    expect(await offline.respond("/today")).toBe(offline.offlinePage);
    // A navigation preload's answer is used as is, no second request.
    const preloaded = worker();
    const early = new Response("early");
    expect(await preloaded.respond("/today", { preload: early })).toBe(early);
    expect(preloaded.fetch).not.toHaveBeenCalled();
  });

  it("leaves the server's own paths, other requests and other origins alone", async () => {
    const w = worker();
    for (const path of [
      "/api",
      "/api/auth/login?return_to=%2Ftoday",
      "/api/auth/callback?code=c&state=s",
      "/feeds/acme/digests.atom?token=af_x",
      "/feeds/acme/widget.json?token=af_x",
      "/s/token",
      "/p/acme/topics/t",
    ]) {
      expect(await w.respond(path), path).toBeUndefined();
    }
    expect(await w.respond("/today", { method: "POST" })).toBeUndefined();
    expect(await w.respond("/api/digests", { mode: "cors" })).toBeUndefined();
    expect(await w.respond("/assets/app.js", { mode: "no-cors" })).toBeUndefined();
    expect(await w.respond("/today", { origin: "https://idp.example" })).toBeUndefined();
    expect(w.fetch).not.toHaveBeenCalled();
  });
});
