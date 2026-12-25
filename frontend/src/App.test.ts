import { afterEach, describe, expect, it, vi } from "vitest";
import { baseCtx, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { useContextStore } from "@/stores/context";

const navNames = async (role: Parameters<typeof spaceCtx>[0]) => {
  mockApi({ "GET /api/members": { body: [] } });
  const { wrapper } = await mountApp("/members", spaceCtx(role));
  const texts = (selector: string) => wrapper.findAll(selector).map((a) => a.text());
  return { sections: texts("[data-test=nav] > a"), space: texts("[data-test=space-menu] a") };
};

describe("App", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the boot error when the context did not load", async () => {
    const { wrapper } = await mountApp("/", baseCtx());
    useContextStore().failed = true;
    await wrapper.vm.$nextTick();
    expect(wrapper.find("[data-test=boot-error]").exists()).toBe(true);
  });

  it("shows the space name and the user's e-mail on a space host", async () => {
    mockApi({ "GET /api/members": { body: [] } });
    const { wrapper } = await mountApp("/members", spaceCtx("viewer"));
    expect(wrapper.find("[data-test=title]").text()).toBe("Acme");
    expect(wrapper.find("[data-test=user]").text()).toBe("me@example.com");
    expect(wrapper.text()).not.toContain("My spaces");
  });

  it("limits the space nav to what the role allows", async () => {
    const sections = ["Dashboard", "Today", "News", "Analyses", "Digests", "Attachments", "Feeds", "Sources", "Series", "Markets", "Search", "Tags", "Skills"];
    expect(await navNames("viewer")).toEqual({ sections, space: ["Members", "Shares", "Feed tokens"] });
    expect(await navNames("editor")).toEqual({ sections, space: ["Members", "Shares", "Feed tokens"] });
    expect(await navNames("admin")).toEqual({ sections, space: ["Members", "Shares", "Feed tokens", "Invitations", "API tokens", "Settings"] });
  });

  it("shows no-access to a non-member, whatever the route", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/tokens", spaceCtx(null));
    expect(wrapper.find("[data-test=no-access]").exists()).toBe(true);
    expect(wrapper.find("[data-test=nav]").exists()).toBe(false);
    expect(fn).not.toHaveBeenCalled();
  });

  it("tells a signed-in non-member who they are and to ask for an invitation", async () => {
    mockApi({});
    const { wrapper } = await mountApp("/members", spaceCtx(null));
    expect(wrapper.find("[data-test=no-access-member]").text()).toBe(
      "You are signed in as me@example.com but have no access to this space. Ask an admin for an invitation.",
    );
    expect(wrapper.find("[data-test=login]").exists()).toBe(false);
  });

  it("offers a logged-out visitor login on the space host, returning to the path", async () => {
    const fn = mockApi({});
    const { wrapper } = await mountApp("/members?x=1", spaceCtx(null, { loggedIn: false }));
    expect(wrapper.find("[data-test=login]").attributes("href")).toBe(
      "/api/auth/login?return_to=%2Fmembers%3Fx%3D1",
    );
    expect(wrapper.find("[data-test=login-failed]").exists()).toBe(false);
    expect(fn).not.toHaveBeenCalled();
  });

  it("reports a failed login on the space host", async () => {
    const { wrapper } = await mountApp("/?login=failed", spaceCtx(null, { loggedIn: false }));
    expect(wrapper.find("[data-test=login-failed]").text()).toBe("Login failed. Please try again.");
  });

  it("renders the not-found view for unknown routes", async () => {
    const { wrapper } = await mountApp("/no/such/page", baseCtx());
    expect(wrapper.find("h1").text()).toBe("Page not found");
  });
});
