import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import type { CrossLink } from "@/api/types";
import { mockApi } from "@/test/helpers";
import { acquire, clearRenderCache } from "./blocks";
import { renderMarkdown } from "./render";

function dom(source: string, options?: Parameters<typeof renderMarkdown>[1]): HTMLElement {
  const el = document.createElement("div");
  el.innerHTML = renderMarkdown(source, options);
  return el;
}

const link = (path: string, available: boolean): CrossLink => ({ path, space: path.split("/")[1]!.slice(1), kind: "analysis", key: "a", available });
const SHA = "a".repeat(64);
const ID = "6f9619ff-8b86-d011-b42d-00c04fc964ff";

describe("cross-space links", () => {
  it("route in the SPA when available", () => {
    const a = dom("[x](/@pub/analyses/a)", { crossLinks: [link("/@pub/analyses/a", true)] }).querySelector("a")!;
    expect(a.getAttribute("href")).toBe("/@pub/analyses/a");
    expect(a.hasAttribute("data-internal")).toBe(true);
  });

  it("render an unavailable one as muted text with a tooltip, matched however it was written", () => {
    const el = dom("[one](/@Pub/analyses/a/#part) and [two](/@pub/analyses/b)", {
      crossLinks: [link("/@pub/analyses/a", false), link("/@pub/analyses/b", true)],
      unavailableLabel: "gone <now>",
    });
    const span = el.querySelector("[data-test=unavailable]")!;
    expect(span.tagName).toBe("SPAN");
    expect(span.getAttribute("title")).toBe("gone <now>");
    // The tooltip is not announced reliably: the label is also visually hidden text, escaped.
    expect(span.innerHTML).toBe('one<span class="sr-only"> (gone &lt;now&gt;)</span>');
    expect(span.textContent).toBe("one (gone <now>)");
    expect(span.hasAttribute("href")).toBe(false);
    expect(el.querySelectorAll("a")).toHaveLength(1);
    expect(el.querySelector("a")!.getAttribute("href")).toBe("/@pub/analyses/b");
  });

  it("keep an image inside an unavailable link as its alt text", () => {
    const el = dom("[![pic](/x.png)](/@pub/analyses/a)", { crossLinks: [link("/@pub/analyses/a", false)] });
    expect(el.querySelector("a")).toBeNull();
    expect(el.querySelector("[data-test=unavailable]")!.textContent).toBe("pic (unavailable)");
  });
});

describe("a followed space's shared text", () => {
  it("shows that space's figures and article images as images", () => {
    const src = `![f](/api/shared/pub/figures/${ID}/${SHA}) ![m](/api/shared/pub/media/0123456789abcdef.png)`;
    const imgs = dom(src, { shared: "pub" }).querySelectorAll("img");
    expect([...imgs].map((i) => i.getAttribute("src"))).toEqual([`/api/shared/pub/figures/${ID}/${SHA}`, "/api/shared/pub/media/0123456789abcdef.png"]);
  });

  it("keeps another space's or a malformed image a link", () => {
    for (const src of [`![f](/api/shared/other/figures/${ID}/${SHA})`, "![m](/api/shared/pub/media/../x)", `![f](/api/shared/pub/figures/${ID}/x)`]) {
      expect(dom(src, { shared: "pub" }).querySelector("img"), src).toBeNull();
    }
    expect(dom(`![f](/api/shared/pub/figures/${ID}/${SHA})`).querySelector("img")).toBeNull();
  });
});

describe("render requests of a followed space", () => {
  beforeEach(() => clearRenderCache());
  afterEach(() => vi.unstubAllGlobals());

  it("name the space and are cached apart from the own space's", async () => {
    const fn = mockApi({ "POST /api/render?space=pub": { text: "<svg/>" }, "POST /api/render": { text: "<svg/>" } });
    const own = acquire("chart", "series: a");
    const shared = acquire("chart", "series: a", "pub");
    await Promise.all([own.promise, shared.promise]);
    await flushPromises();
    expect(fn.mock.calls.map(([url]) => url)).toEqual(["/api/render", "/api/render?space=pub"]);
    own.release();
    shared.release();
  });
});
