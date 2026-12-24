import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { FollowView } from "@/api/types";
import { analysisView, pageView } from "@/test/content";
import { calls, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { LAZY_ROUTE_MS } from "@/test/forms";

const AT = "2026-12-03T12:00:00Z";
const follow = (slug: string, name: string): FollowView => ({ publisher: { slug, name }, description: "", via: "grant", created_at: AT });
const FOLLOWS = { "GET /api/sharing/follows": { body: { items: [follow("pub", "Pub Lab")], total: 1 } } };
const hit = (space: string, kind: string, key: string, title: string) => ({ space, kind, key, title, snippet: "", rank: 1, updated_at: AT });

describe("followed spaces in the sidebar", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("lists them, each opening its reader views", async () => {
    mockApi(FOLLOWS);
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    const link = wrapper.find("[data-test=followed-spaces] a");
    expect(link.text()).toBe("Pub Lab");
    expect(link.attributes("href")).toBe("/@pub/");
  });

  it("marks the current space's link while any of its reader views is open", async () => {
    mockApi({
      "GET /api/sharing/follows": { body: { items: [follow("pub", "Pub Lab"), follow("other", "Other")], total: 2 } },
      "GET /api/shared/pub/topics": { body: { space: { slug: "pub", name: "Pub Lab" }, items: [] } },
    });
    const { wrapper, router } = await mountApp("/@PUB/topics/energy", spaceCtx("viewer"));
    const current = () => wrapper.findAll("[data-test=followed-spaces] a").map((a) => [a.text(), a.attributes("aria-current")]);
    expect(current()).toEqual([
      ["Pub Lab", "page"],
      ["Other", undefined],
    ]);
    await router.push("/");
    await flushPromises();
    expect(current()).toEqual([
      ["Pub Lab", undefined],
      ["Other", undefined],
    ]);
  });

  it("reloads when a listed space turns out unavailable", async () => {
    let items = [follow("pub", "Pub Lab")];
    const fn = mockApi({
      "GET /api/sharing/follows": () => ({ body: { items, total: items.length } }),
      "GET /api/shared/pub/topics": () => {
        items = [];
        return { status: 404, body: { code: "not_found" } };
      },
    });
    const { wrapper } = await mountApp("/@pub/", spaceCtx("viewer"));
    await flushPromises();
    expect(wrapper.find("[data-test=unavailable]").exists()).toBe(true);
    expect(calls(fn).filter((c) => c === "GET /api/sharing/follows")).toHaveLength(2);
    expect(wrapper.find("[data-test=followed-spaces]").exists()).toBe(false);
  });

  it("is hidden while the space follows none", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=followed-spaces]").exists()).toBe(false);
  });
});

describe("merged search", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("searches the own space by default and offers the followed ones", async () => {
    const fn = mockApi({ ...FOLLOWS, "GET /api/search": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/search?q=gas", spaceCtx("viewer"));
    expect(calls(fn)).toContain("GET /api/search?q=gas&offset=0&limit=20");
    const options = wrapper.find("[data-test=filter-spaces]").findAll("option");
    expect(options.map((o) => [o.attributes("value"), o.text()])).toEqual([
      ["", "This space only"],
      ["*", "This and all followed spaces"],
      ["pub", "Only Pub Lab"],
    ]);
  });

  it("passes spaces and opens a followed space's hit in its reader views, labelled", async () => {
    const fn = mockApi({
      ...FOLLOWS,
      "GET /api/search": {
        body: { items: [hit("acme", "analysis", "a", "Own"), hit("pub", "analysis", "b", "Theirs"), hit("pub", "overview", "t/p", "Page")], total: 3 },
      },
    });
    const { wrapper } = await mountApp("/search?q=gas", spaceCtx("viewer"));
    await wrapper.find("[data-test=filter-spaces]").setValue("*");
    await flushPromises();
    expect(calls(fn)).toContain("GET /api/search?q=gas&spaces=*&offset=0&limit=20");
    const hits = wrapper.findAll("[data-test=hit]");
    expect(hits[0]!.find("[data-test=hit-space]").exists()).toBe(false);
    expect(hits[0]!.find("a").attributes("href")).toBe("/analyses/a");
    expect(hits[1]!.find("[data-test=hit-space]").text()).toBe("Pub Lab");
    expect(hits[1]!.find("a").attributes("href")).toBe("/@pub/analyses/b");
    expect(hits[2]!.find("a").attributes("href")).toBe("/@pub/topics/t/overview/p");
  });

  it("disables the space filter with a topic or tag filter and searches the own space then", async () => {
    const fn = mockApi({ ...FOLLOWS, "GET /api/search": { body: { items: [], total: 0 } } });
    const { wrapper } = await mountApp("/search?q=gas&spaces=*&tag=x", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=filter-spaces]").attributes("disabled")).toBeDefined();
    expect(wrapper.find("[data-test=hint-spaces]").text()).toBe("Topic and tag filters search this space only.");
    expect(calls(fn).filter((c) => c.startsWith("GET /api/search"))).toEqual(["GET /api/search?q=gas&tag=x&offset=0&limit=20"]);
  });

  it("explains a space that is no longer followed", async () => {
    mockApi({ ...FOLLOWS, "GET /api/search": { status: 422, body: { code: "validation", fields: { spaces: "unknown" } } } });
    const { wrapper } = await mountApp("/search?q=gas&spaces=gone", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=error]").text()).toBe("A selected space is not followed any more.");
  });
});

describe("cross-space links in the own space's records", () => {
  afterEach(() => vi.unstubAllGlobals());

  const CROSS = [
    { path: "/@pub/analyses/b", space: "pub", kind: "analysis" as const, key: "b", available: true },
    { path: "/@old/topics/t", space: "old", kind: "topic" as const, key: "t", available: false },
  ];

  it("route an available one in the SPA and mute an unavailable one", async () => {
    mockApi({
      "GET /api/analyses/a": { body: analysisView("a", { body: "[theirs](/@pub/analyses/b) [lost](/@old/topics/t)", cross_links: CROSS }) },
    });
    const { wrapper, router } = await mountApp("/analyses/a", spaceCtx("viewer"));
    const body = wrapper.find("[data-test=body]");
    // The label is announced through visually hidden text too.
    expect(body.find("[data-test=unavailable]").text()).toBe("lost (Unavailable: the space is no longer followed or shared, or the record is gone)");
    expect(body.find("[data-test=unavailable]").attributes("title")).toContain("Unavailable");
    expect(body.findAll("a").map((a) => a.attributes("href"))).toEqual(["/@pub/analyses/b"]);
    mockApi({ "GET /api/shared/pub/topics": { body: { space: { slug: "pub", name: "Pub" }, items: [] } } });
    await body.find("a").trigger("click", { button: 0 });
    // The reader views load lazily.
    await vi.waitFor(() => expect(router.currentRoute.value.path).toBe("/@pub/analyses/b"), { timeout: LAZY_ROUTE_MS });
  });

  it("are muted on overview pages too", async () => {
    mockApi({ "GET /api/topics/t/overview/p": { body: pageView("t", "p", { body: "[lost](/@old/topics/t)", cross_links: CROSS }) } });
    const { wrapper } = await mountApp("/topics/t/overview/p", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=body] [data-test=unavailable]").text()).toMatch(/^lost \(Unavailable/);
  });
});
