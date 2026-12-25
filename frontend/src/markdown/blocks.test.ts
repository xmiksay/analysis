import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory, createRouter } from "vue-router";
import Markdown from "@/components/content/Markdown.vue";
import RenderedBlock from "@/components/content/RenderedBlock.vue";
import { i18n, setLocale } from "@/i18n";
import { mockApi, type Reply } from "@/test/helpers";
import { acquire, clearRenderCache, forgetCharts } from "./blocks";
import { renderKindOf, renderMarkdown } from "./render";

const SVG = (title: string) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><title>${title}</title><rect width="10" height="10"/></svg>`;

function setup() {
  setLocale("en");
  const pinia = createPinia();
  setActivePinia(pinia);
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: "/:p(.*)*", component: { render: () => null } }] });
  return { global: { plugins: [pinia, router, i18n] } };
}

/** `POST /api/render` answering by the request's kind and source. */
function renderApi(reply: (body: { kind: string; source: string }) => Reply | Promise<Reply>) {
  return mockApi({ "POST /api/render": (body) => reply(body as { kind: string; source: string }) });
}

const renders = (fn: ReturnType<typeof mockApi>) => fn.mock.calls.filter(([url]) => url === "/api/render");

describe("chart and mermaid fences", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  it("become placeholders holding their escaped source; other fences stay code", () => {
    const html = renderMarkdown("```chart title\nseries: a\ntitle: <script>x</script>\n```\n\n```rust\nfn x() {}\n```\n\n~~~mermaid\ngraph TD\n~~~\n");
    expect(html).toContain('<div class="md-render not-prose" data-render="chart"><pre hidden><code>series: a\ntitle: &lt;script&gt;x&lt;/script&gt;\n</code></pre></div>');
    expect(html).toContain('<div class="md-render not-prose" data-render="mermaid"><pre hidden><code>graph TD\n</code></pre></div>');
    expect(html).toContain('<code class="language-rust">');
    expect(html).not.toContain("<script>");
    expect(renderKindOf(" chart  x")).toBe("chart");
    expect(renderKindOf("Chart")).toBeNull();
    expect(renderKindOf("charts")).toBeNull();
  });

  it("are drawn inline as the server's SVG, labelled by its title or kind", async () => {
    const fn = renderApi(({ kind }) => ({ text: kind === "chart" ? SVG("EUR rates") : SVG("").replace("<title></title>", "") }));
    const wrapper = mount(Markdown, { props: { source: "Intro\n\n```chart\nseries: eur\n```\n\n```mermaid\ngraph TD\n```\n" }, global: setup().global });
    expect(wrapper.find("[data-render=chart]").attributes("aria-busy")).toBe("true");
    expect(wrapper.find("[data-render=chart] [data-test=render-status]").text()).toBe("Drawing…");
    await flushPromises();
    // A chart in two drawings (wide, and narrow for phones), a diagram once.
    expect(renders(fn).map(([, init]) => JSON.parse(String(init?.body)))).toEqual([
      { kind: "chart", source: "series: eur\n" },
      { kind: "chart", source: "series: eur\n", layout: "narrow" },
      { kind: "mermaid", source: "graph TD\n" },
    ]);
    const [, init] = renders(fn)[0]!;
    expect(new Headers(init?.headers).get("Accept")).toBe("image/svg+xml");
    const chart = wrapper.find("[data-render=chart]");
    expect(chart.attributes("aria-busy")).toBeUndefined();
    expect(chart.attributes("data-render-status")).toBe("ok");
    expect(chart.find("svg").attributes()).toMatchObject({ role: "img", "aria-label": "EUR rates" });
    expect(chart.find("[data-test=render-status]").exists()).toBe(false);
    // The viewport picks one: the narrow drawing below sm (640 px), the wide one from it on.
    const boxes = chart.findAll("[data-layout]");
    expect(boxes.map((b) => [b.attributes("data-layout"), b.classes().join(" ")])).toEqual([
      ["wide", "hidden sm:block"],
      ["narrow", "sm:hidden"],
    ]);
    expect(boxes.every((b) => b.find("svg[role=img]").exists())).toBe(true);
    const diagram = wrapper.find("[data-render=mermaid]");
    expect(diagram.find("[data-layout]").exists()).toBe(false);
    expect(diagram.findAll("svg")).toHaveLength(1);
    expect(diagram.find("svg").attributes("aria-label")).toBe("Diagram");
  });

  it("show the server's error box, marked as an error", async () => {
    renderApi(() => ({ text: SVG("Unknown series: x"), headers: { "X-Render-Status": "error" } }));
    const wrapper = mount(Markdown, { props: { source: "```chart\nseries: x\n```" }, global: setup().global });
    await flushPromises();
    const block = wrapper.find("[data-render=chart]");
    expect(block.attributes("data-render-status")).toBe("error");
    expect(block.find("svg").attributes("aria-label")).toBe("Unknown series: x");
  });

  it("show a chart's one drawing at every width when the other fails", async () => {
    mockApi({
      "POST /api/render": (body) => ((body as { layout?: string }).layout === "narrow" ? { status: 503, body: { code: "busy" } } : { text: SVG("Wide") }),
    });
    const wrapper = mount(Markdown, { props: { source: "```chart\nseries: x\n```" }, global: setup().global });
    await flushPromises();
    const block = wrapper.find("[data-render=chart]");
    expect(block.attributes("data-render-status")).toBe("ok");
    expect(block.findAll("svg")).toHaveLength(1);
    expect(block.find("[data-layout]").exists()).toBe(false);
    expect(block.find("svg").attributes("aria-label")).toBe("Wide");
  });

  it("fall back to their source when the request fails", async () => {
    renderApi(() => ({ status: 400, body: { code: "bad_request" } }));
    const wrapper = mount(Markdown, { props: { source: "```mermaid\ngraph TD\n```" }, global: setup().global });
    await flushPromises();
    const block = wrapper.find("[data-render=mermaid]");
    expect(block.attributes("data-render-status")).toBe("failed");
    expect(block.find("[role=alert]").text()).toBe("The drawing could not be loaded.");
    expect(block.find("pre").attributes("hidden")).toBeUndefined();
    expect(block.find("svg").exists()).toBe(false);
  });

  it("share one request per identical block, also across texts", async () => {
    const fn = renderApi(() => ({ text: SVG("c") }));
    const source = "```chart\nseries: a\n```\n\n```chart\nseries: a\n```";
    const global = setup().global;
    const a = mount(Markdown, { props: { source }, global });
    const b = mount(Markdown, { props: { source }, global });
    await flushPromises();
    // One request per drawing.
    expect(renders(fn)).toHaveLength(2);
    expect(a.findAll("svg")).toHaveLength(4);
    expect(b.findAll("svg")).toHaveLength(4);
  });

  it("abort a request nobody waits for after unmount", async () => {
    let signal: AbortSignal | null | undefined;
    const fn = mockApi({});
    fn.mockImplementation((_url: string, init?: RequestInit) => {
      signal = init?.signal;
      return new Promise<Response>(() => {});
    });
    const wrapper = mount(Markdown, { props: { source: "```chart\nseries: slow\n```" }, global: setup().global });
    await flushPromises();
    expect(signal?.aborted).toBe(false);
    wrapper.unmount();
    expect(signal?.aborted).toBe(true);
  });

  it("are drawn again after the text changes", async () => {
    const fn = renderApi(({ source }) => ({ text: SVG(source.trim()) }));
    const wrapper = mount(Markdown, { props: { source: "```chart\nseries: a\n```" }, global: setup().global });
    await flushPromises();
    await wrapper.setProps({ source: "```chart\nseries: b\n```" });
    await flushPromises();
    expect(renders(fn)).toHaveLength(4);
    expect(wrapper.find("svg").attributes("aria-label")).toBe("series: b");
  });

  it("RenderedBlock draws a source outside markdown", async () => {
    const fn = renderApi(() => ({ text: SVG("s") }));
    const wrapper = mount(RenderedBlock, { props: { kind: "chart", source: "series: a\n" }, global: setup().global });
    await flushPromises();
    expect(wrapper.find("svg").attributes("role")).toBe("img");
    await wrapper.setProps({ source: "series: b\n" });
    await flushPromises();
    expect(renders(fn)).toHaveLength(4);
    expect(wrapper.findAll("svg")).toHaveLength(2);
  });
});

describe("render cache", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  /** Acquires and lets go of `source`'s answer (settled, so prunable). */
  async function draw(source: string, kind: "chart" | "mermaid" = "chart") {
    const { promise, release } = acquire(kind, source);
    await promise;
    release();
  }

  it("keeps a chart 60 s and a diagram an hour", async () => {
    const fn = renderApi(() => ({ text: SVG("x") }));
    const now = vi.spyOn(Date, "now").mockReturnValue(1_000_000);
    await draw("c");
    await draw("m", "mermaid");
    now.mockReturnValue(1_000_000 + 60_000);
    await draw("c");
    expect(renders(fn)).toHaveLength(2);
    now.mockReturnValue(1_000_000 + 61_000);
    await draw("c");
    await draw("m", "mermaid");
    expect(renders(fn)).toHaveLength(3);
    now.mockReturnValue(1_000_000 + 3_601_000);
    await draw("m", "mermaid");
    expect(renders(fn)).toHaveLength(4);
  });

  it("drops the least recently used answer past 200, a reuse counting as use", async () => {
    const fn = renderApi(() => ({ text: SVG("x") }));
    for (let i = 0; i < 200; i++) await draw(`s${i}`);
    await draw("s0");
    await draw("s200");
    expect(renders(fn)).toHaveLength(201);
    await draw("s0");
    expect(renders(fn)).toHaveLength(201);
    await draw("s1");
    expect(renders(fn)).toHaveLength(202);
  });

  it("keeps at most 16 MiB of answers; an answer in use stays", async () => {
    const big = `<svg xmlns="http://www.w3.org/2000/svg"><desc>${"x".repeat(6 * 1024 * 1024)}</desc></svg>`;
    const fn = renderApi(() => ({ text: big }));
    const held = acquire("chart", "a");
    await held.promise;
    await draw("b");
    await draw("c");
    await draw("d");
    expect(renders(fn)).toHaveLength(4);
    await draw("a");
    await draw("d");
    expect(renders(fn)).toHaveLength(4);
    await draw("b");
    expect(renders(fn)).toHaveLength(5);
    held.release();
  });

  it("forgets the charts after a write, not the diagrams", async () => {
    const fn = renderApi(() => ({ text: SVG("x") }));
    await draw("c");
    await draw("m", "mermaid");
    forgetCharts();
    await draw("c");
    await draw("m", "mermaid");
    expect(renders(fn).map(([, init]) => JSON.parse(String(init?.body)).kind)).toEqual(["chart", "mermaid", "chart"]);
  });
});

describe("RenderedBlock", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  it("keeps a request another block shares when its source changes", async () => {
    // The pending requests of `series: a`, its wide and its narrow drawing.
    const pending: { signal?: AbortSignal | null; answer: (r: Response) => void }[] = [];
    const fn = mockApi({});
    fn.mockImplementation((_url: string, init?: RequestInit) => {
      const body = JSON.parse(String(init?.body)) as { source: string };
      if (body.source === "series: b\n") return Promise.resolve(new Response(SVG("b"), { headers: { "Content-Type": "image/svg+xml" } }));
      return new Promise<Response>((answer) => pending.push({ signal: init?.signal, answer }));
    });
    const global = setup().global;
    const one = mount(RenderedBlock, { props: { kind: "chart", source: "series: a\n" }, global });
    const two = mount(RenderedBlock, { props: { kind: "chart", source: "series: a\n" }, global });
    await flushPromises();
    await one.setProps({ source: "series: b\n" });
    await flushPromises();
    expect(pending.map((p) => p.signal?.aborted)).toEqual([false, false]);
    pending.forEach((p) => p.answer(new Response(SVG("a"), { headers: { "Content-Type": "image/svg+xml" } })));
    await flushPromises();
    expect(one.find("svg").attributes("aria-label")).toBe("b");
    expect(two.find("svg").attributes("aria-label")).toBe("a");
    expect(renders(fn)).toHaveLength(4);
  });

  it("draws again on a new revision, its status cleared while it loads", async () => {
    let n = 0;
    const fn = renderApi(() => ({ text: SVG(`v${++n}`) }));
    const wrapper = mount(RenderedBlock, { props: { kind: "chart", source: "series: a\n" }, global: setup().global });
    await flushPromises();
    expect(wrapper.attributes("data-render-status")).toBe("ok");
    forgetCharts();
    await wrapper.setProps({ revision: 1 });
    expect(wrapper.attributes("data-render-status")).toBeUndefined();
    expect(wrapper.attributes("aria-busy")).toBe("true");
    await flushPromises();
    // Wide and narrow each time: v1 / v2, then v3 / v4.
    expect(renders(fn)).toHaveLength(4);
    expect(wrapper.find("svg").attributes("aria-label")).toBe("v3");
  });

  it("routes an app link of the drawing through the router", async () => {
    renderApi(() => ({ text: '<svg xmlns="http://www.w3.org/2000/svg"><a href="/topics/t"><text>t</text></a></svg>' }));
    const plugins = setup().global.plugins;
    const router = plugins[1] as ReturnType<typeof createRouter>;
    const wrapper = mount(RenderedBlock, { props: { kind: "mermaid", source: "graph TD\n" }, global: { plugins } });
    await flushPromises();
    await wrapper.find("text").trigger("click");
    await flushPromises();
    expect(router.currentRoute.value.path).toBe("/topics/t");
  });
});
