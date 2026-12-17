import { afterEach, describe, expect, it, vi } from "vitest";
import { BASE_URL, baseCtx, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { useContextStore } from "@/stores/context";

const navNames = async (role: Parameters<typeof spaceCtx>[0]) => {
  mockApi({ "GET /api/members": { body: [] } });
  const { wrapper } = await mountApp("/members", spaceCtx(role));
  return wrapper.findAll("[data-test=nav] a").map((a) => a.text());
};

describe("App", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the boot error when the context did not load", async () => {
    const { wrapper } = await mountApp("/", baseCtx(false));
    useContextStore().failed = true;
    await wrapper.vm.$nextTick();
    expect(wrapper.find("[data-test=boot-error]").exists()).toBe(true);
  });

  it("shows the space name and the user's e-mail on a space host", async () => {
    mockApi({ "GET /api/members": { body: [] } });
    const { wrapper } = await mountApp("/members", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=title]").text()).toBe("Acme");
    expect(wrapper.find("[data-test=user]").text()).toBe("me@example.com");
    expect(wrapper.find(`a[href="${BASE_URL}"]`).text()).toBe("My spaces");
  });

  it("limits the space nav to what the role allows", async () => {
    expect(await navNames("viewer")).toEqual(["Members"]);
    expect(await navNames("editor")).toEqual(["Members"]);
    expect(await navNames("admin")).toEqual(["Members", "Invitations", "API tokens", "Settings"]);
  });

  it("shows no-access to a non-member, whatever the route", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/tokens", spaceCtx(null));
    expect(wrapper.find("[data-test=no-access]").exists()).toBe(true);
    expect(wrapper.find("[data-test=nav]").exists()).toBe(false);
    expect(fn).not.toHaveBeenCalled();
  });

  it("renders the not-found view for unknown routes", async () => {
    const { wrapper } = await mountApp("/no/such/page", baseCtx(false));
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
