// The installable app (docs/plan/digests.md → E): the manifest and the service worker of a space host.

/** Members only (it names the space): fetched with the session cookie, which a manifest otherwise goes without. */
export const MANIFEST = "/api/space/manifest";
export const SERVICE_WORKER = "/sw.js";

/**
 * Makes the page installable for a member of the space (`space` from `/api/context`; `null`: the base host, a
 * visitor or an outsider — nothing to install): links the manifest, names the home-screen icon on iOS (Safari
 * takes it from this tag) and registers the service worker. `register` is off in the Vite dev server, whose
 * reloads a worker would only get in the way of.
 */
export function setupPwa(space: { name: string } | null, register: boolean = import.meta.env.PROD): void {
  if (!space) return;
  const link = document.createElement("link");
  link.rel = "manifest";
  link.href = MANIFEST;
  link.crossOrigin = "use-credentials";
  const title = document.createElement("meta");
  title.name = "apple-mobile-web-app-title";
  title.content = space.name;
  document.head.append(link, title);
  if (register && "serviceWorker" in navigator) {
    // Only the install and the offline page depend on it: the app works without.
    navigator.serviceWorker.register(SERVICE_WORKER, { scope: "/" }).catch((e: unknown) => console.warn("service worker", e));
  }
}
