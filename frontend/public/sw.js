// The installable app's service worker (docs/plan/digests.md → E): an offline page for the SPA's own
// navigations, nothing else. It caches no data — `/api` answers must stay fresh and authenticated — and
// leaves every server-side path alone: the API with the OIDC login, the digest feeds, the public shares
// and pages. A plain script, no imports: it is served as-is from `public/`.

// Bump with every change of offline.html: the browser reinstalls a worker only when this file changes
// (`src/pwa.test.ts` pins the page's hash to this name).
const CACHE = "analysis-offline-v1";
const OFFLINE = "/offline.html";
/** Paths the server answers itself (`/feeds` alone is the SPA's feeds page; `/feeds/{space}/…` are the feeds). */
const SERVER_PREFIXES = ["/api/", "/feeds/", "/s/", "/p/"];

const bypass = (path) => path === "/api" || SERVER_PREFIXES.some((p) => path.startsWith(p));

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => cache.add(new Request(OFFLINE, { cache: "reload" })))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      // The navigation starts while the worker boots, not after.
      .then(() => self.registration.navigationPreload?.enable())
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.mode !== "navigate" || request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || bypass(url.pathname)) return;
  // The network as always; the offline page only when there is none (a server error still shows).
  event.respondWith(
    Promise.resolve(event.preloadResponse)
      .then((preloaded) => preloaded ?? fetch(request))
      .catch(() => caches.match(OFFLINE).then((page) => page ?? Response.error())),
  );
});
