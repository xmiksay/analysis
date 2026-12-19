import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory, createRouter } from "vue-router";
import Markdown from "@/components/content/Markdown.vue";
import RenderedBlock from "@/components/content/RenderedBlock.vue";
import { i18n, setLocale } from "@/i18n";
import { mockApi, type Reply } from "@/test/helpers";
import { clearRenderCache, svgElement } from "./blocks";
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
    expect(renders(fn).map(([, init]) => JSON.parse(String(init?.body)))).toEqual([
      { kind: "chart", source: "series: eur\n" },
      { kind: "mermaid", source: "graph TD\n" },
    ]);
    const [, init] = renders(fn)[0]!;
    expect(new Headers(init?.headers).get("Accept")).toBe("image/svg+xml");
    const chart = wrapper.find("[data-render=chart]");
    expect(chart.attributes("aria-busy")).toBeUndefined();
    expect(chart.attributes("data-render-status")).toBe("ok");
    expect(chart.find("svg").attributes()).toMatchObject({ role: "img", "aria-label": "EUR rates" });
    expect(chart.find("[data-test=render-status]").exists()).toBe(false);
    expect(wrapper.find("[data-render=mermaid] svg").attributes("aria-label")).toBe("Diagram");
  });

  it("show the server's error box, marked as an error", async () => {
    renderApi(() => ({ text: SVG("Unknown series: x"), headers: { "X-Render-Status": "error" } }));
    const wrapper = mount(Markdown, { props: { source: "```chart\nseries: x\n```" }, global: setup().global });
    await flushPromises();
    const block = wrapper.find("[data-render=chart]");
    expect(block.attributes("data-render-status")).toBe("error");
    expect(block.find("svg").attributes("aria-label")).toBe("Unknown series: x");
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
    expect(renders(fn)).toHaveLength(1);
    expect(a.findAll("svg")).toHaveLength(2);
    expect(b.findAll("svg")).toHaveLength(2);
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
    expect(renders(fn)).toHaveLength(2);
    expect(wrapper.find("svg").attributes("aria-label")).toBe("series: b");
  });

  it("RenderedBlock draws a source outside markdown", async () => {
    const fn = renderApi(() => ({ text: SVG("s") }));
    const wrapper = mount(RenderedBlock, { props: { kind: "chart", source: "series: a\n" }, global: setup().global });
    await flushPromises();
    expect(wrapper.find("svg").attributes("role")).toBe("img");
    await wrapper.setProps({ source: "series: b\n" });
    await flushPromises();
    expect(renders(fn)).toHaveLength(2);
    expect(wrapper.findAll("svg")).toHaveLength(1);
  });
});

describe("svgElement", () => {
  it("drops scripts, foreign content and handlers once more; refuses what is not an SVG", () => {
    const svg = svgElement(
      '<svg xmlns="http://www.w3.org/2000/svg" onload="x()"><script>x()</script><foreignObject><p>x</p></foreignObject><a href="#a" onclick="y()"><text>t</text></a></svg>',
      "Chart",
    )!;
    expect(svg.outerHTML).not.toMatch(/script|foreignObject|onload|onclick/);
    expect(svg.querySelector("text")?.textContent).toBe("t");
    expect(svg.getAttribute("aria-label")).toBe("Chart");
    expect(svgElement("<html><body>x</body></html>", "Chart")).toBeNull();
    expect(svgElement("not xml <", "Chart")).toBeNull();
  });
});
