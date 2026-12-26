import { describe, expect, it } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import type { Context } from "@/api/types";
import { useContextStore } from "@/stores/context";
import { baseCtx, spaceCtx } from "@/test/helpers";
import { createAppRouter } from ".";

async function resolve(ctx: Context, path: string) {
  setActivePinia(createPinia());
  useContextStore().ctx = ctx;
  const router = createAppRouter(createMemoryHistory(), ctx.kind);
  await router.push(path);
  return router.currentRoute.value.name;
}

describe("router", () => {
  it("serves the base routes on the base host", async () => {
    expect(await resolve(baseCtx(), "/")).toBe("home");
    expect(await resolve(baseCtx(), "/invite/abc")).toBe("not-found");
    expect(await resolve(baseCtx(), "/members")).toBe("not-found");
  });

  it("serves the space routes on a space host", async () => {
    expect(await resolve(spaceCtx("viewer"), "/")).toBe("dashboard");
    expect(await resolve(spaceCtx("viewer"), "/members")).toBe("members");
    expect(await resolve(spaceCtx("viewer"), "/invite/abc")).toBe("invite");
    expect(await resolve(spaceCtx(null), "/invite/abc")).toBe("invite");
  });

  it.each([
    ["/news", "news"],
    ["/news/0b7c", "news-item"],
    ["/analyses", "analyses"],
    ["/analyses/a", "analysis"],
    ["/topics/t", "topic"],
    ["/topics/t/overview/p", "overview-page"],
    ["/topics/t/review", "review"],
    ["/Topics/t/Review/", "review"],
    ["/search", "search"],
    ["/attachments", "attachments"],
    ["/attachments/6f9619ff-8b86-d011-b42d-00c04fc964ff", "attachment"],
    ["/digests", "digests"],
    ["/digests/2026-12-24T12:00:00Z", "digest"],
    ["/@pub/digests", "shared-digests"],
    ["/@pub/digests/2026-12-24T12:00:00Z", "shared-digest"],
    ["/@pub/news", "shared-news"],
  ])("opens the reading route %s to viewers", async (path, name) => {
    expect(await resolve(spaceCtx("viewer"), path)).toBe(name);
  });

  it("keeps the reading routes off the base host", async () => {
    expect(await resolve(baseCtx(), "/news")).toBe("not-found");
    expect(await resolve(baseCtx(), "/topics/t")).toBe("not-found");
  });

  it.each(["/invitations", "/tokens", "/settings"])("keeps %s from viewers and editors", async (path) => {
    expect(await resolve(spaceCtx("viewer"), path)).toBe("not-found");
    expect(await resolve(spaceCtx("editor"), path)).toBe("not-found");
  });

  it.each(["/invitations", "/tokens", "/settings"])("opens %s to admins and owners", async (path) => {
    const name = path.slice(1);
    expect(await resolve(spaceCtx("admin"), path)).toBe(name);
    expect(await resolve(spaceCtx("owner"), path)).toBe(name);
  });

  it("keeps the requested URL when the guard refuses", async () => {
    setActivePinia(createPinia());
    useContextStore().ctx = spaceCtx("viewer");
    const router = createAppRouter(createMemoryHistory(), "space");
    await router.push("/tokens");
    expect(router.currentRoute.value.fullPath).toBe("/tokens");
  });
});
