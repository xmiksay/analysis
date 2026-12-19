import { afterEach, describe, expect, it, vi } from "vitest";
import { mockApi, mountApp, spaceCtx } from "@/test/helpers";
import { analysisView, page, pageView, topic, topicDetail, version } from "@/test/content";

// Write actions are the editors': a viewer sees none of them and cannot open the edit routes.
const REPLIES = {
  "GET /api/topics": { body: page([topic("t")]) },
  "GET /api/topics/t": { body: topicDetail("t", { pages: [{ slug: "p", title: "P", summary: "", position: 0, tags: [], updated_at: "2026-12-01T10:00:00Z", stale: false, newer_analyses: 0 }] }) },
  "GET /api/topics/t/overview/p": { body: pageView("t", "p") },
  "GET /api/topics/t/overview/p/versions": { body: page([version("v1", true)]) },
  "GET /api/analyses/a": { body: analysisView("a") },
  "GET /api/analyses": { body: page([]) },
  "GET /api/tags": { body: page([]) },
};

describe("role gating of the editing UI", () => {
  afterEach(() => vi.unstubAllGlobals());

  const PAGES = ["/topics/t", "/topics/t/overview/p", "/analyses/a", "/analyses"];
  const EDIT_UI = ["[data-test=actions]", "[data-test=new-topic]", "[data-test=new-analysis]", "[data-test=order-p]"];

  it.each(PAGES)("a viewer gets no edit actions on %s", async (path) => {
    mockApi(REPLIES);
    const { wrapper } = await mountApp(path, spaceCtx("viewer"));
    for (const sel of EDIT_UI) expect(wrapper.find(sel).exists(), sel).toBe(false);
  });

  const EDITOR_UI: [string, string][] = [
    ["/topics/t", "[data-test=topic-actions]"],
    ["/topics/t/overview/p", "[data-test=actions] [data-test=edit]"],
    ["/analyses/a", "[data-test=actions] [data-test=edit]"],
    ["/analyses", "[data-test=new-analysis]"],
  ];

  it.each(EDITOR_UI)("an editor gets them on %s", async (path, selector) => {
    mockApi(REPLIES);
    const { wrapper } = await mountApp(path, spaceCtx("editor"));
    expect(wrapper.find(selector).exists()).toBe(true);
    expect(wrapper.find("[data-test=new-topic]").exists()).toBe(true);
  });

  it.each(["/new/topic", "/topics/t/edit", "/topics/t/new-page", "/topics/t/review/edit", "/new/analysis", "/analyses/a/edit", "/new/skill", "/skills/s/edit", "/new/news", "/news/n1/edit", "/sources/x.cz/edit", "/attachments/a1/edit"])(
    "a viewer cannot open %s",
    async (path) => {
      mockApi(REPLIES);
      const { wrapper } = await mountApp(path, spaceCtx("viewer"));
      expect(wrapper.find("h1").text()).toBe("Page not found");
    },
  );
});
