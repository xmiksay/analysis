import { vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import type { Context, Role } from "@/api/types";
import App from "@/App.vue";
import { i18n, setLocale } from "@/i18n";
import { createAppRouter } from "@/router";
import { useContextStore } from "@/stores/context";

export const BASE_URL = "http://analysis.localhost:5173";
export const ME = { id: "u-me", email: "me@example.com", name: "Me" };

export function baseCtx(loggedIn = true): Context {
  return { kind: "base", base_url: BASE_URL, user: loggedIn ? ME : null };
}

/** A space host as seen by a member with `role`; `null` = not a member. */
export function spaceCtx(role: Role | null): Context {
  return {
    kind: "space",
    base_url: BASE_URL,
    user: ME,
    space: role ? { slug: "acme", name: "Acme" } : null,
    role,
  };
}

export type Reply = { status?: number; body?: unknown };

/**
 * Stubs `fetch` with replies keyed by `"METHOD /path"`; anything else is a 404.
 * A function reply gets the parsed JSON body of the request.
 */
export function mockApi(replies: Record<string, Reply | ((body: unknown) => Reply)>) {
  const fn = vi.fn((url: string, init?: RequestInit) => {
    const key = `${init?.method ?? "GET"} ${url}`;
    const entry = replies[key];
    const body: unknown = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    const reply = typeof entry === "function" ? entry(body) : (entry ?? { status: 404, body: { code: "not_found" } });
    const status = reply.status ?? 200;
    const payload = status === 204 ? null : JSON.stringify(reply.body ?? null);
    return Promise.resolve(new Response(payload, { status, headers: { "Content-Type": "application/json" } }));
  });
  vi.stubGlobal("fetch", fn);
  return fn;
}

/** The `"METHOD /path"` keys of every request made through `fn`. */
export function calls(fn: ReturnType<typeof mockApi>): string[] {
  return fn.mock.calls.map(([url, init]) => `${init?.method ?? "GET"} ${url}`);
}

/** Mounts the whole app at `path` with the given boot context (English). */
export async function mountApp(path: string, ctx: Context) {
  setLocale("en");
  const pinia = createPinia();
  setActivePinia(pinia);
  useContextStore(pinia).ctx = ctx;
  const router = createAppRouter(createMemoryHistory(), ctx.kind);
  await router.push(path);
  const wrapper = mount(App, { global: { plugins: [pinia, router, i18n] } });
  await flushPromises();
  return { wrapper, router };
}
