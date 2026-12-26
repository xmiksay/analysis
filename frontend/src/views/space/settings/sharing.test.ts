import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, type VueWrapper } from "@vue/test-utils";
import { useContextStore } from "@/stores/context";
import { calls, mockApi, mountApp, spaceCtx, type Reply } from "@/test/helpers";
import { SETTINGS } from "@/test/settings";

vi.mock("@/navigate", () => ({ goTo: vi.fn() }));

const AT = "2026-12-03T12:00:00Z";
const ref = (slug: string, name: string) => ({ slug, name });
const page = <T>(items: T[]) => ({ body: { items, total: items.length } });

/** The public spaces; `followed` overrides which of them this space follows (by default only `pub`). */
function directory(followed: Record<string, boolean> = {}) {
  const f: Record<string, boolean> = { pub: true, ...followed };
  return page([
    { space: ref("open", "Open"), description: "", followed: f.open ?? false },
    { space: ref("delta", "Delta"), description: "Grid data", followed: f.delta ?? false },
    { space: ref("pub", "Pub"), description: "", followed: f.pub ?? false },
  ]);
}

const LISTS: Record<string, Reply> = {
  "GET /api/sharing/grants": page([
    { reader: "beta", name: "Beta", followed: true, created_at: AT },
    { reader: "gamma", name: null, followed: false, created_at: AT },
  ]),
  "GET /api/sharing/followers": page([{ reader: ref("beta", "Beta"), via: "grant", created_at: AT }]),
  "GET /api/sharing/offers": page([{ publisher: ref("delta", "Delta"), description: "Grid data", created_at: AT }]),
  "GET /api/sharing/directory": directory(),
  "GET /api/sharing/follows": page([{ publisher: ref("pub", "Pub"), description: "", via: "public", created_at: AT }]),
};

const PUB_FOLLOW = { publisher: ref("pub", "Pub"), description: "", via: "public", created_at: AT };
const DELTA_FOLLOW = { publisher: ref("delta", "Delta"), description: "Grid data", via: "grant", created_at: AT };

/** The requests made after the last `call`. */
const after = (fn: ReturnType<typeof mockApi>, call: string) => {
  const log = calls(fn);
  return log.slice(log.lastIndexOf(call) + 1);
};

async function openSharing(replies: Record<string, Reply | ((body: unknown) => Reply)> = {}) {
  const fn = mockApi({ "GET /api/space/settings": { body: SETTINGS }, ...LISTS, ...replies });
  const { wrapper } = await mountApp("/settings", spaceCtx("owner"));
  await wrapper.find("[data-test=tab-sharing]").trigger("click");
  await flushPromises();
  return { wrapper, fn };
}

async function confirmIn(wrapper: VueWrapper, selector: string) {
  await wrapper.find(`${selector} [data-test=confirm-open]`).trigger("click");
  await wrapper.find("[data-test=confirm-yes]").trigger("click");
  await flushPromises();
}

describe("settings: sharing", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is not offered to admins", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/settings", spaceCtx("admin"));
    expect(wrapper.find("[data-test=tab-sharing]").exists()).toBe(false);
  });

  it("lists grants, followers, what can be followed and the follows", async () => {
    const { wrapper } = await openSharing();
    expect(wrapper.find("[data-test=grant-beta]").text()).toContain("follows");
    expect(wrapper.find("[data-test=grant-gamma]").text()).toContain("not accepted yet");
    // Not followed yet: only its slug, never its name.
    expect(wrapper.find("[data-test=grant-gamma]").text()).toContain("gamma");
    expect(wrapper.find("[data-test=follower-beta]").text()).toContain("granted");
    // An offer and a public space are listed once each; a followed one only among the follows.
    expect(wrapper.findAll("[data-test=available] li").map((li) => li.attributes("data-test"))).toEqual(["available-delta", "available-open"]);
    expect(wrapper.find("[data-test=available-delta]").text()).toContain("granted to you");
    expect(wrapper.find("[data-test=follow-pub] a").attributes("href")).toBe("/@pub/");
  });

  it("saves visibility, indexing and description into the context", async () => {
    const saved = { ...spaceCtx("owner").space!, visibility: "public", indexable: true, description: "Our results" };
    const { wrapper, fn } = await openSharing({ "PUT /api/sharing": { body: saved } });
    expect(wrapper.find("[data-test=indexable-private]").exists()).toBe(true);
    await wrapper.find("[data-test=visibility-public]").setValue(true);
    expect(wrapper.find("[data-test=indexable-private]").exists()).toBe(false);
    await wrapper.find("[data-test=indexable]").setValue(true);
    await wrapper.find("[data-test=description]").setValue("  Our results ");
    await wrapper.find("[data-test=visibility-form]").trigger("submit");
    await flushPromises();
    const put = fn.mock.calls.find(([url, init]) => url === "/api/sharing" && init?.method === "PUT");
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ visibility: "public", indexable: true, share_news: false, description: "Our results" });
    expect(useContextStore().space?.visibility).toBe("public");
    expect(wrapper.text()).toContain("Saved.");
  });

  it("switches sharing the triaged news, explaining what is shared", async () => {
    const saved = { ...spaceCtx("owner").space!, share_news: true };
    const { wrapper, fn } = await openSharing({ "PUT /api/sharing": { body: saved } });
    const box = wrapper.find<HTMLInputElement>("[data-test=share-news]");
    expect(box.element.checked).toBe(false);
    expect(wrapper.find("[data-test=visibility-form]").text()).toContain("Never the articles");
    await box.setValue(true);
    await wrapper.find("[data-test=visibility-form]").trigger("submit");
    await flushPromises();
    const put = fn.mock.calls.find(([url, init]) => url === "/api/sharing" && init?.method === "PUT");
    expect(JSON.parse(String(put?.[1]?.body))).toMatchObject({ share_news: true });
    expect(useContextStore().space?.share_news).toBe(true);
  });

  it("grants read by slug and explains the refusals", async () => {
    let reply: Reply = { status: 422, body: { code: "validation", fields: { reader: "unknown" } } };
    const { wrapper, fn } = await openSharing({ "POST /api/sharing/grants": () => reply });
    const grant = async (slug: string) => {
      await wrapper.find("[data-test=grant-reader]").setValue(slug);
      await wrapper.find("[data-test=grant-form]").trigger("submit");
      await flushPromises();
    };
    await grant("nobody");
    expect(wrapper.find("[data-test=grant-error]").text()).toBe("No space has this slug.");
    reply = { status: 422, body: { code: "validation", fields: { reader: "self" } } };
    await grant("acme");
    expect(wrapper.find("[data-test=grant-error]").text()).toBe("A space cannot grant read to itself.");
    reply = { status: 422, body: { code: "too_many_grants" } };
    await grant("x");
    expect(wrapper.find("[data-test=grant-error]").text()).toContain("maximum of 100 spaces");
    reply = { status: 201, body: { reader: "zeta", name: null, followed: false, created_at: AT } };
    await grant(" Zeta ");
    expect(JSON.parse(String(fn.mock.calls.filter(([u, init]) => u === "/api/sharing/grants" && init?.method === "POST").at(-1)?.[1]?.body))).toEqual({ reader: "zeta" });
    expect(wrapper.text()).toContain("Read granted to zeta.");
  });

  it("revokes a grant after confirming and shows the lists as now", async () => {
    let revoked = false;
    const { wrapper, fn } = await openSharing({
      "DELETE /api/sharing/grants/beta": () => {
        revoked = true;
        return { status: 204 };
      },
      "GET /api/sharing/grants": () => (revoked ? page([{ reader: "gamma", name: null, followed: false, created_at: AT }]) : LISTS["GET /api/sharing/grants"]!),
      "GET /api/sharing/followers": () => (revoked ? page([]) : LISTS["GET /api/sharing/followers"]!),
    });
    await wrapper.find("[data-test=grant-beta] [data-test=confirm-open]").trigger("click");
    expect(wrapper.find("[data-test=confirm-message]").text()).toBe("Revoke read for Beta? Their follow ends now.");
    await wrapper.find("[data-test=confirm-yes]").trigger("click");
    await flushPromises();
    expect(after(fn, "DELETE /api/sharing/grants/beta")).toEqual(expect.arrayContaining(["GET /api/sharing/grants", "GET /api/sharing/followers"]));
    expect(wrapper.find("[data-test=grant-beta]").exists()).toBe(false);
    expect(wrapper.find("[data-test=grant-gamma]").exists()).toBe(true);
    expect(wrapper.find("[data-test=follower-beta]").exists()).toBe(false);
  });

  it("follows an offered space, explains the cap and lists the follow", async () => {
    let reply: Reply = { status: 422, body: { code: "too_many_follows" } };
    let followed = false;
    const { wrapper, fn } = await openSharing({
      "PUT /api/sharing/follows/delta": () => {
        followed = reply.status === 201;
        return reply;
      },
      "GET /api/sharing/offers": () => (followed ? page([]) : LISTS["GET /api/sharing/offers"]!),
      "GET /api/sharing/follows": () => (followed ? page([PUB_FOLLOW, DELTA_FOLLOW]) : page([PUB_FOLLOW])),
      "GET /api/sharing/directory": () => directory({ delta: followed }),
    });
    await wrapper.find("[data-test=available-delta] [data-test=follow]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=follow-error]").text()).toContain("maximum of 100 spaces");
    expect(wrapper.find("[data-test=unfollow-error]").exists()).toBe(false);
    reply = { status: 201, body: DELTA_FOLLOW };
    await wrapper.find("[data-test=available-delta] [data-test=follow]").trigger("click");
    await flushPromises();
    expect(calls(fn).filter((c) => c === "PUT /api/sharing/follows/delta")).toHaveLength(2);
    expect(wrapper.find("[data-test=follow-error]").exists()).toBe(false);
    expect(after(fn, "PUT /api/sharing/follows/delta")).toContain("GET /api/sharing/follows");
    expect(wrapper.find("[data-test=available-delta]").exists()).toBe(false);
    expect(wrapper.find("[data-test=follow-delta]").exists()).toBe(true);
    // The sidebar's list is the same store: it shows the new follow at once.
    expect(wrapper.find("[data-test=followed-spaces]").text()).toContain("Delta");
  });

  it("reloads what can be followed after a refused follow", async () => {
    let revoked = false;
    const { wrapper, fn } = await openSharing({
      // The offer was revoked meanwhile.
      "PUT /api/sharing/follows/delta": () => {
        revoked = true;
        return { status: 404, body: { code: "not_found" } };
      },
      "GET /api/sharing/offers": () => (revoked ? page([]) : LISTS["GET /api/sharing/offers"]!),
    });
    await wrapper.find("[data-test=available-delta] [data-test=follow]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-test=follow-error]").exists()).toBe(true);
    expect(after(fn, "PUT /api/sharing/follows/delta")).toContain("GET /api/sharing/offers");
    // Delta stays listed only as the public space it also is.
    expect(wrapper.find("[data-test=available-delta]").text()).toContain("public");
  });

  it("unfollows after confirming and shows the space as followable again", async () => {
    let unfollowed = false;
    const { wrapper, fn } = await openSharing({
      "DELETE /api/sharing/follows/pub": () => {
        unfollowed = true;
        return { status: 204 };
      },
      "GET /api/sharing/follows": () => (unfollowed ? page([]) : page([PUB_FOLLOW])),
      "GET /api/sharing/directory": () => directory({ pub: !unfollowed }),
    });
    expect(wrapper.find("[data-test=followed-spaces]").text()).toContain("Pub");
    await confirmIn(wrapper, "[data-test=follow-pub]");
    expect(after(fn, "DELETE /api/sharing/follows/pub")).toContain("GET /api/sharing/follows");
    expect(wrapper.find("[data-test=follow-pub]").exists()).toBe(false);
    expect(wrapper.find("[data-test=available-pub]").exists()).toBe(true);
    expect(wrapper.find("[data-test=followed-spaces]").exists()).toBe(false);
  });

  it("shows an unfollow's failure at the follows, not at the follow buttons", async () => {
    const { wrapper } = await openSharing({ "DELETE /api/sharing/follows/pub": { status: 404, body: { code: "not_found" } } });
    await confirmIn(wrapper, "[data-test=follow-pub]");
    expect(wrapper.find("[data-test=follows] [data-test=unfollow-error]").exists()).toBe(true);
    expect(wrapper.find("[data-test=follow-error]").exists()).toBe(false);
  });

  it("keeps the visibility when saving it fails", async () => {
    const { wrapper, fn } = await openSharing({ "PUT /api/sharing": { status: 500, body: { code: "internal" } } });
    await wrapper.find("[data-test=visibility-public]").setValue(true);
    await wrapper.find("[data-test=visibility-form]").trigger("submit");
    await flushPromises();
    expect(wrapper.find("[data-test=visibility-form] [data-test=error]").exists()).toBe(true);
    expect(wrapper.text()).not.toContain("Saved.");
    expect(useContextStore().space?.visibility).toBe("private");
    expect(after(fn, "PUT /api/sharing")).toEqual([]);
  });
});
