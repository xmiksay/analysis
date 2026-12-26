import { vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import type { Context, Role } from "@/api/types";
import App from "@/App.vue";
import { i18n, setLocale } from "@/i18n";
import { createAppRouter } from "@/router";
import { useContextStore } from "@/stores/context";

export const ME = { id: "u-me", email: "me@example.com", name: "Me" };
/** A local build: no commit or date injected. */
export const BUILD: Context["build"] = { version: "0.7.1", commit: "dev", built_at: "dev" };

/** The base host knows no user, space or role. */
export function baseCtx(): Context {
  return { kind: "base", build: BUILD };
}

/**
 * A space host as seen by a member with `role`; `null` = not a member.
 * `loggedIn: false` = an anonymous visitor (then never a member).
 */
export function spaceCtx(role: Role | null, { loggedIn = true, managedByIdp = false } = {}): Context {
  return {
    kind: "space",
    build: BUILD,
    user: loggedIn ? ME : null,
    space:
      role && loggedIn
        ? {
            slug: "acme",
            name: "Acme",
            managed_by_idp: managedByIdp,
            mcp_remove_tools: false,
            mcp_output_schemas: false,
            visibility: "private",
            indexable: false,
            description: "",
            share_news: false,
          }
        : null,
    role: loggedIn ? role : null,
  };
}

/** `text`: a non-JSON body (an SVG of `POST /api/render`) sent with `headers`. */
export type Reply = { status?: number; body?: unknown; text?: string; headers?: Record<string, string> };

/** Requests the layout makes on every member page: the sidebar's topic tree and followed spaces. */
export const LAYOUT_CALLS = ["GET /api/topics", "GET /api/sharing/follows"];

/**
 * Stubs `fetch` with replies keyed by `"METHOD /path?query"`, else by `"METHOD /path"`; anything else is a 404.
 * The sidebar's topic tree and followed spaces answer empty unless a reply is given. A function reply gets the parsed JSON body; it
 * may answer with a promise (a request held open, e.g. to act while it is in flight).
 */
export function mockApi(replies: Record<string, Reply | ((body: unknown) => Reply | Promise<Reply>)>) {
  const all: typeof replies = {
    "GET /api/topics": { body: { items: [], total: 0 } },
    "GET /api/sharing/follows": { body: { items: [], total: 0 } },
    ...replies,
  };
  const fn = vi.fn((url: string, init?: RequestInit) => {
    const key = `${init?.method ?? "GET"} ${url}`;
    const entry = all[key] ?? all[key.split("?")[0]!];
    const body: unknown = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    const reply = typeof entry === "function" ? entry(body) : (entry ?? { status: 404, body: { code: "not_found" } });
    return Promise.resolve(reply).then((r) => {
      const status = r.status ?? 200;
      if (r.text !== undefined) return new Response(r.text, { status, headers: { "Content-Type": "image/svg+xml", ...r.headers } });
      const payload = status === 204 ? null : JSON.stringify(r.body ?? null);
      return new Response(payload, { status, headers: { "Content-Type": "application/json" } });
    });
  });
  vi.stubGlobal("fetch", fn);
  return fn;
}

/** The `"METHOD /path"` keys of every request made through `fn`. */
export function calls(fn: ReturnType<typeof mockApi>): string[] {
  return fn.mock.calls.map(([url, init]) => `${init?.method ?? "GET"} ${url}`);
}

/** `calls` without the layout's own requests. */
export function pageCalls(fn: ReturnType<typeof mockApi>): string[] {
  return calls(fn).filter((c) => !LAYOUT_CALLS.includes(c));
}

/** The chart sources sent to `POST /api/render`, once each: the wide drawings (every chart is also drawn narrow). */
export function chartSources(fn: ReturnType<typeof mockApi>): string[] {
  return fn.mock.calls
    .filter(([url]) => url === "/api/render")
    .map(([, init]) => JSON.parse(String(init?.body)) as { source: string; layout?: string })
    .filter((b) => b.layout === undefined)
    .map((b) => b.source);
}

/** Mounts the whole app at `path` with the given boot context (English); `attach` for focus tests (unmount after). */
export async function mountApp(path: string, ctx: Context, { attach = false } = {}) {
  setLocale("en");
  const pinia = createPinia();
  setActivePinia(pinia);
  useContextStore(pinia).ctx = ctx;
  const router = createAppRouter(createMemoryHistory(), ctx.kind);
  await router.push(path);
  const wrapper = mount(App, { global: { plugins: [pinia, router, i18n] }, attachTo: attach ? document.body : undefined });
  await flushPromises();
  return { wrapper, router };
}
