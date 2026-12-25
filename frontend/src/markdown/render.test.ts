import { describe, expect, it } from "vitest";
import { isAllowedUrl, isRouterPath, renderMarkdown, snippetHtml } from "./render";

/** The rendered HTML parsed, for asserting on elements instead of strings. */
function dom(source: string, options?: Parameters<typeof renderMarkdown>[1]): HTMLElement {
  const el = document.createElement("div");
  el.innerHTML = renderMarkdown(source, options);
  return el;
}

describe("link policy", () => {
  it.each(["https://x.cz/a", "http://x.cz", "HTTPS://X.CZ", "mailto:a@x.cz", "/analyses/a", "/news/1#x"])(
    "allows %s",
    (url) => expect(isAllowedUrl(url)).toBe(true),
  );

  it.each(["javascript:alert(1)", "data:text/html,x", "ftp://x.cz", "//evil.com/a", "/\\evil.com", "file:///etc", "vbscript:x", "analyses/a"])(
    "refuses %s",
    (url) => expect(isAllowedUrl(url)).toBe(false),
  );

  it("renders a refused link as plain text", () => {
    const el = dom("[click](javascript:alert(1)) and [p](//evil.com) and [v](vbscript:msgbox(1))");
    expect(el.querySelector("a")).toBeNull();
    expect(el.textContent).toContain("click");
  });

  it("keeps /\\host a same-origin path: the backslash is percent-encoded", () => {
    for (const src of ["[q](/\\evil.com)", "[q](/\\\\evil.com)"]) {
      expect(dom(src).querySelector("a")!.getAttribute("href")).toBe("/%5Cevil.com");
    }
  });

  it.each(["<javascript:alert(1)>", "<vbscript:msgbox(1)>", "<data:text/html,x>"])("refuses the autolink %s", (src) => {
    expect(dom(src).querySelector("a")).toBeNull();
  });

  it.each([
    "[x](&#106;avascript:alert(1))",
    "[x](java&#115;cript:alert(1))",
    "[x](javascript&colon;alert(1))",
    "[x](&#x6A;avascript:alert(1))",
    "[x](%6Aavascript:alert(1))",
  ])("refuses the encoded scheme in %s", (src) => {
    expect(dom(src).querySelector("a")).toBeNull();
  });

  it("opens external links in a new tab without referrer, marked external", () => {
    const a = dom("[x](https://x.cz/a)").querySelector("a")!;
    expect(a.getAttribute("href")).toBe("https://x.cz/a");
    expect(a.getAttribute("target")).toBe("_blank");
    expect(a.getAttribute("rel")).toBe("noopener noreferrer nofollow");
    expect(a.querySelector(".md-ext")).not.toBeNull();
    expect(a.hasAttribute("data-internal")).toBe(false);
  });

  it("linkifies bare URLs as external links", () => {
    const a = dom("see https://x.cz/b now").querySelector("a")!;
    expect(a.getAttribute("href")).toBe("https://x.cz/b");
    expect(a.getAttribute("target")).toBe("_blank");
  });

  it("keeps mailto links in the tab", () => {
    const a = dom("[mail](mailto:a@x.cz)").querySelector("a")!;
    expect(a.getAttribute("href")).toBe("mailto:a@x.cz");
    expect(a.hasAttribute("target")).toBe(false);
  });
});

describe("internal links", () => {
  it.each(["/analyses/a", "/news/0b7c-1", "/topics/t", "/topics/t/overview/p", "/topics/t/review", "/Analyses/a/#x"])(
    "routes %s through the router",
    (path) => {
      expect(isRouterPath(path)).toBe(true);
      const a = dom(`[x](${path})`).querySelector("a")!;
      expect(a.hasAttribute("data-internal")).toBe(true);
      expect(a.hasAttribute("target")).toBe(false);
      expect(a.querySelector(".md-ext")).toBeNull();
    },
  );

  it("leaves API paths to the browser", () => {
    expect(isRouterPath("/api/media/k.png")).toBe(false);
    expect(isRouterPath("/api")).toBe(false);
    expect(isRouterPath("/apis")).toBe(true);
    expect(dom("[x](/api/media/k.png)").querySelector("a")!.hasAttribute("data-internal")).toBe(false);
  });
});

describe("images", () => {
  it("shows proxied media lazily without referrer when images are on", () => {
    const img = dom("![chart](/api/media/0123456789abcdef.png)", { images: true }).querySelector("img")!;
    expect(img.getAttribute("src")).toBe("/api/media/0123456789abcdef.png");
    expect(img.getAttribute("alt")).toBe("chart");
    expect(img.getAttribute("loading")).toBe("lazy");
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
  });

  it("turns any other image into a link labelled by its alt text", () => {
    const el = dom("![a <chart>](https://x.cz/i.png)");
    expect(el.querySelector("img")).toBeNull();
    const a = el.querySelector("a")!;
    expect(a.getAttribute("href")).toBe("https://x.cz/i.png");
    expect(a.textContent).toBe("a <chart>↗");
    expect(a.getAttribute("target")).toBe("_blank");
  });

  it("labels an image link without alt text by its URL", () => {
    expect(dom("![](/img/x.png)").querySelector("a")!.textContent).toBe("/img/x.png");
  });

  it("links proxied media when images are off (anything but a news article)", () => {
    const el = dom("![chart](/api/media/0123456789abcdef.png)");
    expect(el.querySelector("img")).toBeNull();
    const a = el.querySelector("a")!;
    expect(a.getAttribute("href")).toBe("/api/media/0123456789abcdef.png");
    expect(a.textContent).toBe("chart");
  });

  it("never nests links: an image inside a link keeps only its alt text", () => {
    const el = dom("[![logo <b>](https://x.cz/i.png) and ![m](/api/media/0123456789abcdef.png)](https://x.cz/a)");
    const links = el.querySelectorAll("a");
    expect(links).toHaveLength(1);
    expect(links[0]!.getAttribute("href")).toBe("https://x.cz/a");
    expect(links[0]!.querySelector("a")).toBeNull();
    expect(links[0]!.textContent).toBe("logo <b> and m↗");
  });

  it("keeps a proxied image inside a link when images are on", () => {
    const a = dom("[![m](/api/media/0123456789abcdef.png)](https://x.cz/a)", { images: true }).querySelector("a")!;
    expect(a.querySelector("img")!.getAttribute("src")).toBe("/api/media/0123456789abcdef.png");
  });

  it.each([
    ["a key without an extension", "/api/media/0123456789abcdef"],
    ["each image extension", "/api/media/0123456789abcdef.avif"],
  ])("shows proxied media: %s", (_, src) => {
    expect(dom(`![m](${src})`, { images: true }).querySelector("img")!.getAttribute("src")).toBe(src);
  });

  it.each([
    ["a parent segment", "/api/media/../attachments/x/file"],
    ["an escaped parent segment", "/api/media/%2e%2e/attachments/x/file"],
    ["a query", "/api/media/0123456789abcdef.png?x=1"],
    ["a fragment", "/api/media/0123456789abcdef.png#x"],
    ["uppercase hex", "/api/media/0123456789ABCDEF.png"],
    ["an uppercase extension", "/api/media/0123456789abcdef.PNG"],
    ["a short key", "/api/media/3fa9.png"],
    ["a non-image extension", "/api/media/0123456789abcdef.svg"],
    ["an uppercase prefix", "/API/media/0123456789abcdef.png"],
  ])("links media that is not a server key: %s", (_, src) => {
    const el = dom(`![m](${src})`, { images: true });
    expect(el.querySelector("img")).toBeNull();
    expect(el.querySelector("a")).not.toBeNull();
  });

  describe("attachment figures", () => {
    const ID = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    const SHA = "ab".repeat(32);
    const figure = `/api/attachments/${ID}/figures/${SHA}`;

    it("shows the figures of the given attachment, lazily without referrer", () => {
      const img = dom(`![fig](${figure})`, { figures: ID }).querySelector("img")!;
      expect(img.getAttribute("src")).toBe(figure);
      expect(img.getAttribute("loading")).toBe("lazy");
      expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
    });

    it("shows them next to proxied media in a PDF article", () => {
      const el = dom(`![a](/api/media/0123456789abcdef.png) ![b](${figure})`, { images: true, figures: ID });
      expect([...el.querySelectorAll("img")].map((i) => i.getAttribute("src"))).toEqual(["/api/media/0123456789abcdef.png", figure]);
    });

    it.each([
      ["no attachment given (any other text)", `![f](${figure})`, {}],
      ["another attachment's figure", `![f](/api/attachments/00000000-0000-0000-0000-000000000000/figures/${SHA})`, { figures: ID }],
      ["not a figure path", `![f](/api/attachments/${ID}/file)`, { figures: ID }],
      ["a path below a figure", `![f](${figure}/x)`, { figures: ID }],
      ["a parent segment", `![f](/api/attachments/${ID}/figures/../file)`, { figures: ID }],
      ["an escaped parent segment", `![f](/api/attachments/${ID}/figures/%2e%2e/${SHA})`, { figures: ID }],
      ["a query", `![f](${figure}?x=1)`, { figures: ID }],
      ["a fragment", `![f](${figure}#x)`, { figures: ID }],
      ["an uppercase digest", `![f](/api/attachments/${ID}/figures/${SHA.toUpperCase()})`, { figures: ID }],
      ["an uppercase id", `![f](/api/attachments/${ID.toUpperCase()}/figures/${SHA})`, { figures: ID }],
      ["an uppercase prefix", `![f](/API/attachments/${ID}/figures/${SHA})`, { figures: ID }],
      ["proxied media without images on", "![f](/api/media/0123456789abcdef.png)", { figures: ID }],
    ])("links instead: %s", (_, source, options) => {
      const el = dom(source, options);
      expect(el.querySelector("img")).toBeNull();
      expect(el.querySelector("a")).not.toBeNull();
    });
  });

  it("drops an image with a refused source", () => {
    const el = dom("![x](data:image/png;base64,AAAA)");
    expect(el.querySelector("img")).toBeNull();
    expect(el.querySelector("a")).toBeNull();
  });
});

describe("linked news", () => {
  const linkedNews = [{ url: "https://www.x.cz/a", id: "n-1", title: "A" }];

  it("links a stored news URL to the news item, with the original beside it", () => {
    const el = dom("read [this](https://www.x.cz/a)", { linkedNews, originalLabel: "original" });
    const [internal, original] = el.querySelectorAll("a");
    expect(internal!.getAttribute("href")).toBe("/news/n-1");
    expect(internal!.hasAttribute("data-internal")).toBe(true);
    expect(internal!.textContent).toBe("this");
    expect(original!.getAttribute("href")).toBe("https://www.x.cz/a");
    expect(original!.getAttribute("target")).toBe("_blank");
    expect(original!.textContent).toBe("original↗");
  });

  it("maps linkified URLs too, and leaves other URLs alone", () => {
    const el = dom("https://www.x.cz/a and https://y.cz", { linkedNews });
    const hrefs = [...el.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(hrefs).toEqual(["/news/n-1", "https://www.x.cz/a", "https://y.cz"]);
  });
});

describe("rendering", () => {
  it("escapes raw HTML", () => {
    const el = dom('<script>alert(1)</script>\n\n<img src=x onerror="alert(1)"> <b>bold</b>');
    expect(el.querySelector("script")).toBeNull();
    expect(el.querySelector("img")).toBeNull();
    expect(el.querySelector("b")).toBeNull();
    expect(el.textContent).toContain("<script>alert(1)</script>");
  });

  it("supports GFM tables and strikethrough", () => {
    const el = dom("| a | b |\n|---|---|\n| 1 | 2 |\n\n~~gone~~");
    expect(el.querySelector("table td")?.textContent).toBe("1");
    expect(el.querySelector("s")?.textContent).toBe("gone");
  });

  it("puts a table in its own scroll box (a wide one never widens the page)", () => {
    const el = dom("| a | b |\n|---|---|\n| 1 | 2 |");
    expect(el.querySelector("table")?.parentElement?.className).toBe("md-table");
  });

  it("has no math and no typographer", () => {
    const html = renderMarkdown("$x^2$ -- (c) \"q\"");
    expect(html).toContain("$x^2$ -- (c) &quot;q&quot;");
  });
});

describe("snippetHtml", () => {
  it("escapes the snippet and keeps only the match marks", () => {
    expect(snippetHtml("a <b>hit</b> <i>x</i> & [l](/x)")).toBe(
      "a <mark>hit</mark> &lt;i&gt;x&lt;/i&gt; &amp; [l](/x)",
    );
  });
});
