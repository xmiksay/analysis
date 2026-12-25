import { describe, expect, it } from "vitest";
import { svgElement } from "./svg";

const wrap = (inner: string, attrs = "") =>
  `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ${attrs}>${inner}</svg>`;
const html = (inner: string, attrs = "") => svgElement(wrap(inner, attrs), "Chart")!.outerHTML;

describe("svgElement", () => {
  it("drops scripts, foreign content and handlers once more; refuses what is not an SVG", () => {
    const svg = svgElement(wrap('<script>x()</script><foreignObject><p>x</p></foreignObject><a href="#a" onclick="y()"><text>t</text></a>', 'onload="x()"'), "Chart")!;
    expect(svg.outerHTML).not.toMatch(/script|foreignObject|onload|onclick/);
    expect(svg.querySelector("text")?.textContent).toBe("t");
    expect(svg.getAttribute("aria-label")).toBe("Chart");
    expect(svgElement("<html><body>x</body></html>", "Chart")).toBeNull();
    expect(svgElement("not xml <", "Chart")).toBeNull();
  });

  it("scales to its container on a phone: the viewBox kept, never wider than the box, the height following", () => {
    const svg = svgElement(wrap("<rect/>", 'viewBox="0 0 1026.5 176" width="1026.5" height="176" style="max-width: 1026.5px;"'), "Chart")!;
    expect(svg.getAttribute("viewBox")).toBe("0 0 1026.5 176");
    expect(svg.style.maxWidth).toBe("100%");
    expect(svg.style.height).toBe("auto");
  });

  it("drops <style>, <set>, <animateMotion>, <image>, <iframe> with their subtree", () => {
    const out = html(
      '<style>body{display:none}</style><set attributeName="href" to="javascript:alert(1)"/><animateMotion path="M0 0"/>' +
        '<image href="https://x.cz/i.png"/><iframe src="https://x.cz"/><g><rect width="1"/></g>',
    );
    expect(out).not.toMatch(/style>|<set|animateMotion|<image|iframe|javascript/);
    expect(out).toContain("<rect");
  });

  it("drops an animation of a link", () => {
    expect(html('<a href="#x"><animate attributeName="href" values="javascript:alert(1)"/></a>')).not.toMatch(/animate|javascript/);
    expect(html('<rect><animate attributeName="opacity" values="0;1"/></rect>')).toContain("<animate");
  });

  it("drops elements of another namespace (XHTML <h:meta>, unknown prefixes)", () => {
    const out = html('<h:meta xmlns:h="http://www.w3.org/1999/xhtml" http-equiv="refresh" content="0;url=https://evil"/><x:y xmlns:x="urn:x"/><g/>');
    expect(out).not.toMatch(/meta|refresh|x:y/);
    expect(out).toContain("<g");
  });

  it("keeps an href only when #id, http(s) on a, or a plain app path on a", () => {
    const link = (href: string, el = "a", attr = "href") => {
      const svg = svgElement(wrap(`<${el} ${attr}="${href}"/>`), "c")!;
      const node = svg.firstElementChild!;
      return node.getAttribute("href") ?? node.getAttributeNS("http://www.w3.org/1999/xlink", "href");
    };
    expect(link("javascript:alert(1)")).toBeNull();
    expect(link("javascript:alert(1)", "a", "xlink:href")).toBeNull();
    expect(link(" JavaScript:alert(1)", "use")).toBeNull();
    expect(link("data:text/html,x")).toBeNull();
    expect(link("/analyses/../../api/x")).toBeNull();
    expect(link("/analyses/%2e%2e/api")).toBeNull();
    expect(link("//evil.cz/x")).toBeNull();
    expect(link("https://x.cz/a", "use")).toBeNull();
    expect(link("/analyses/a", "use")).toBeNull();
    expect(link("https://x.cz/a")).toBe("https://x.cz/a");
    expect(link("/analyses/a")).toBe("/analyses/a");
    expect(link("#g", "use", "xlink:href")).toBe("#g");
  });

  it("drops class, on* and namespaced attributes but xlink:href", () => {
    const out = html('<rect class="fixed inset-0" onmouseover="x()" xml:space="preserve" xlink:title="t" fill="red"/>');
    expect(out).not.toMatch(/class=|onmouseover|xml:space|xlink:title/);
    expect(out).toContain('fill="red"');
  });

  it("marks app links for the router and opens external ones in a new tab", () => {
    const svg = svgElement(wrap('<a href="/topics/t"><text>in</text></a><a xlink:href="https://x.cz"><text>out</text></a><a href="/api/media/k"/>'), "c")!;
    const [inner, outer, api] = Array.from(svg.querySelectorAll("a"));
    expect(inner!.hasAttribute("data-internal")).toBe(true);
    expect(outer!.getAttribute("target")).toBe("_blank");
    expect(outer!.getAttribute("rel")).toBe("noopener noreferrer nofollow");
    expect(api!.hasAttribute("data-internal")).toBe(false);
  });

  it("prefixes ids per inserted drawing, with their references", () => {
    const source = wrap(
      '<defs><clipPath id="c"><rect/></clipPath><linearGradient id="g"/></defs><g clip-path="url(#c)" style="fill: url(#g)" aria-labelledby="t other"><title id="t">x</title><use href="#g"/></g>',
    );
    const a = svgElement(source, "c")!;
    const b = svgElement(source, "c")!;
    const ids = (svg: SVGSVGElement) => Array.from(svg.querySelectorAll("[id]")).map((e) => e.id);
    expect(ids(a).some((id) => ids(b).includes(id))).toBe(false);
    const clip = a.querySelector("clipPath")!.id;
    const grad = a.querySelector("linearGradient")!.id;
    const g = a.querySelector("g")!;
    expect(g.getAttribute("clip-path")).toBe(`url(#${clip})`);
    expect(g.getAttribute("style")).toBe(`fill: url(#${grad})`);
    expect(g.getAttribute("aria-labelledby")).toBe(`${a.querySelector("title")!.id} other`);
    expect(a.querySelector("use")!.getAttribute("href")).toBe(`#${grad}`);
  });

  it("is labelled by its own title only", () => {
    expect(svgElement(wrap("<g><title>inner</title></g>"), "Chart")!.getAttribute("aria-label")).toBe("Chart");
    expect(svgElement(wrap("<title> Rates </title><g><title>inner</title></g>"), "Chart")!.getAttribute("aria-label")).toBe("Rates");
  });
});
