import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory, createRouter } from "vue-router";
import { i18n, setLocale } from "@/i18n";
import { mockApi } from "@/test/helpers";
import { tag } from "@/test/content";
import DiffView from "@/views/topics/DiffView.vue";
import Backlinks from "./Backlinks.vue";
import Markdown from "./Markdown.vue";
import TagChips from "./TagChips.vue";

function setup() {
  setLocale("en");
  const pinia = createPinia();
  setActivePinia(pinia);
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: "/:p(.*)*", component: { render: () => null } }] });
  return { router, global: { plugins: [pinia, router, i18n] } };
}

describe("Markdown", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("navigates internal links in the SPA", async () => {
    const { router, global } = setup();
    await router.push("/");
    const wrapper = mount(Markdown, { props: { source: "[n](/news/n-1) [x](https://x.cz)" }, global });
    await wrapper.find("a[data-internal]").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe("/news/n-1");
  });

  it("leaves modified clicks and external links to the browser", async () => {
    const { router, global } = setup();
    await router.push("/");
    const wrapper = mount(Markdown, { props: { source: "[n](/news/n-1) [x](https://x.cz)" }, global });
    const push = vi.spyOn(router, "push");
    await wrapper.find("a[data-internal]").trigger("click", { ctrlKey: true });
    await wrapper.find("a[target=_blank]").trigger("click");
    expect(push).not.toHaveBeenCalled();
  });

  it("labels the original of a linked news item in the current language", () => {
    const { global } = setup();
    setLocale("cs");
    const wrapper = mount(Markdown, {
      props: { source: "[a](https://x.cz/a)", linkedNews: [{ url: "https://x.cz/a", id: "n-1", title: "A" }] },
      global,
    });
    expect(wrapper.find(".md-original").text()).toBe("originál↗");
    setLocale("en");
  });
});

describe("TagChips", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows tag objects with their color and resolves slugs through the tags store", async () => {
    const fn = mockApi({ "GET /api/tags": { body: { items: [tag("ai", "#ff0000")], total: 1 } } });
    const { global } = setup();
    const wrapper = mount(TagChips, { props: { tags: ["ai", "deleted"] }, global });
    await flushPromises();
    const chips = wrapper.findAll("li");
    expect(chips.map((c) => c.text())).toEqual(["Tag ai"]);
    expect(chips[0]!.attributes("style")).toContain("background-color: rgb(255, 0, 0)");
    mount(TagChips, { props: { tags: ["ai"] }, global });
    await flushPromises();
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it("loads nothing for tag objects", () => {
    const fn = mockApi({});
    const { global } = setup();
    const wrapper = mount(TagChips, { props: { tags: [{ slug: "x", name: "X", color: "#000000" }] }, global });
    expect(wrapper.text()).toBe("X");
    expect(fn).not.toHaveBeenCalled();
  });
});

describe("Backlinks", () => {
  it("links each record by kind and counts the rest", () => {
    const { global } = setup();
    const wrapper = mount(Backlinks, {
      props: {
        backlinks: [
          { kind: "analysis", key: "a", title: "A" },
          { kind: "overview_page", key: "t/p", title: "P" },
          { kind: "review", key: "t", title: "T" },
          { kind: "news", key: "n-1", title: "N" },
        ],
        total: 6,
      },
      global,
    });
    expect(wrapper.findAll("a").map((a) => a.attributes("href"))).toEqual([
      "/analyses/a",
      "/topics/t/overview/p",
      "/topics/t/review",
      "/news/n-1",
    ]);
    expect(wrapper.text()).toContain("Linked from (6)");
    expect(wrapper.text()).toContain("…and 2 more");
  });

  it("renders nothing without backlinks", () => {
    const { global } = setup();
    expect(mount(Backlinks, { props: { backlinks: [], total: 0 }, global }).find("section").exists()).toBe(false);
  });
});

describe("DiffView", () => {
  it("shows a unified line diff", () => {
    const wrapper = mount(DiffView, { props: { before: "a\nb\n", after: "a\nc\n" } });
    const lines = wrapper.findAll("[data-kind]").map((l) => [l.attributes("data-kind"), l.text()]);
    expect(lines).toEqual([
      ["same", "a"],
      ["del", "- b"],
      ["add", "+ c"],
    ]);
  });
});
