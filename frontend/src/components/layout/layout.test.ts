import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { baseCtx, mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { page, topic, topicDetail } from "@/test/content";

const KEY = "analysis.topics.collapsed";
const TOPICS = [
  topic("root", { position: 1 }),
  topic("first", { position: 0 }),
  topic("mid", { parent_id: "id-root", parent: "root" }),
  topic("leaf", { parent_id: "id-mid", parent: "mid" }),
];

async function mountAt(path: string, attach = false) {
  mockApi({
    "GET /api/topics": { body: page(TOPICS) },
    "GET /api/topics/leaf": { body: topicDetail("leaf") },
    "GET /api/topics/first": { body: topicDetail("first") },
    "GET /api/members": { body: [] },
  });
  return mountApp(path, spaceCtx("viewer"), { attach });
}

const escape = () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));

describe("topic tree sidebar", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("shows the tree in position order and highlights the open topic", async () => {
    const { wrapper } = await mountAt("/topics/leaf");
    const tree = wrapper.find("[data-test=topic-tree]");
    expect(tree.findAll("li > div a").map((a) => a.text())).toEqual(["FIRST", "ROOT", "MID", "LEAF"]);
    expect(tree.find("[aria-current=page]").text()).toBe("LEAF");
  });

  it("collapses a node and remembers it", async () => {
    const { wrapper } = await mountAt("/members");
    await wrapper.find("[data-test=topic-root] [data-test=toggle]").trigger("click");
    expect(wrapper.find("[data-test=topic-mid]").exists()).toBe(false);
    expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual(["id-root"]);
  });

  it("starts collapsed as remembered, but opens the open topic's ancestors", async () => {
    localStorage.setItem(KEY, JSON.stringify(["id-root", "id-mid"]));
    const collapsed = await mountAt("/members");
    expect(collapsed.wrapper.find("[data-test=topic-mid]").exists()).toBe(false);
    const open = await mountAt("/topics/leaf");
    expect(open.wrapper.find("[data-test=topic-leaf]").exists()).toBe(true);
  });

  it("works when storage throws", async () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const { wrapper } = await mountAt("/members");
    await wrapper.find("[data-test=topic-root] [data-test=toggle]").trigger("click");
    expect(wrapper.find("[data-test=topic-mid]").exists()).toBe(false);
  });

  it("opens as a drawer on narrow screens and closes on navigation", async () => {
    const { wrapper, router } = await mountAt("/members");
    const sidebar = () => wrapper.find("[data-test=sidebar]");
    expect(sidebar().classes()).toContain("hidden");
    await wrapper.find("[data-test=sidebar-toggle]").trigger("click");
    expect(sidebar().classes()).toContain("fixed");
    await router.push("/topics/first");
    await flushPromises();
    expect(sidebar().classes()).toContain("hidden");
  });

  it("moves focus into the drawer and back to the toggle on Escape", async () => {
    const { wrapper } = await mountAt("/members", true);
    const toggle = wrapper.find("[data-test=sidebar-toggle]");
    expect(toggle.attributes("aria-expanded")).toBe("false");
    expect(toggle.attributes("aria-controls")).toBe("topic-drawer");
    (toggle.element as HTMLElement).focus();
    await toggle.trigger("click");
    await flushPromises();
    expect(toggle.attributes("aria-expanded")).toBe("true");
    expect(document.activeElement).toBe(wrapper.find("#topic-drawer").element);
    escape();
    await flushPromises();
    expect(wrapper.find("[data-test=sidebar]").classes()).toContain("hidden");
    expect(document.activeElement).toBe(toggle.element);
    wrapper.unmount();
  });

  it("closes the space menu on an outside click and on Escape", async () => {
    const { wrapper } = await mountAt("/members", true);
    const menu = wrapper.find("[data-test=space-menu]").element as HTMLDetailsElement;
    menu.open = true;
    document.body.click();
    expect(menu.open).toBe(false);
    menu.open = true;
    (menu.querySelector("a") as HTMLElement).click();
    expect(menu.open).toBe(true);
    escape();
    expect(menu.open).toBe(false);
    expect(document.activeElement).toBe(menu.querySelector("summary"));
    wrapper.unmount();
  });

  it("has no sidebar on the base host", async () => {
    const { wrapper } = await mountApp("/", baseCtx());
    expect(wrapper.find("[data-test=sidebar]").exists()).toBe(false);
  });
});
