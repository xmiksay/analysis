import { isAppPath, isRouterPath } from "./render";

const SVG_NS = "http://www.w3.org/2000/svg";
const XLINK_NS = "http://www.w3.org/1999/xlink";

/** Dropped with their subtree, whatever the server let through: they run code, load or style outside the drawing. */
const DROPPED = new Set(["script", "style", "foreignObject", "iframe", "image", "set", "animateMotion"]);
const EXT_REL = "noopener noreferrer nofollow";

/** An app path without `.` / `..` segments or their escapes (`/analyses/../../api/x` would leave the record). */
function isPlainAppPath(url: string): boolean {
  if (!isAppPath(url) || /%(?:2e|2f|5c)/i.test(url)) return false;
  return !url
    .split(/[?#]/)[0]!
    .split(/[/\\]/)
    .some((s) => s === "." || s === "..");
}

/** `#id` anywhere; on `a` also an `http(s)` URL or a plain app path (docs/api/series.md → The SVG sanitizer). */
function allowedHref(el: Element, value: string): boolean {
  if (/^#[\w.:-]+$/.test(value)) return true;
  return el.localName === "a" && (/^https?:\/\//i.test(value) || isPlainAppPath(value));
}

/**
 * The second layer under the server's allowlist sanitizer: if it ever lets something through, this still keeps
 * the inserted drawing inert — only SVG elements, none of `DROPPED`, no `on*` handlers, no `class` (the app's CSS
 * could restyle the page), no namespaced attribute but `xlink:href`, no `href` but the allowed ones.
 */
function filter(root: Element): void {
  for (const el of Array.from(root.querySelectorAll("*"))) {
    // Already gone with a dropped ancestor.
    if (!root.contains(el)) continue;
    if (el.namespaceURI !== SVG_NS || DROPPED.has(el.localName)) {
      el.remove();
      continue;
    }
    // An animation could set a link to anything at run time.
    if (/^animate/.test(el.localName) && /href$/i.test(el.getAttribute("attributeName") ?? "")) el.remove();
  }
  for (const el of [root, ...Array.from(root.querySelectorAll("*"))]) {
    for (const attr of Array.from(el.attributes)) {
      const xlinkHref = attr.namespaceURI === XLINK_NS && attr.localName === "href";
      const drop =
        /^on/i.test(attr.localName) ||
        attr.localName === "class" ||
        (attr.namespaceURI !== null && !xlinkHref) ||
        ((attr.localName === "href" || xlinkHref) && !allowedHref(el, attr.value.trim()));
      if (drop) el.removeAttributeNode(attr);
    }
  }
}

/** Links of the drawing as in markdown: app paths through the router (`data-internal`), the rest in a new tab. */
function decorateLinks(root: Element): void {
  for (const a of Array.from(root.getElementsByTagNameNS(SVG_NS, "a"))) {
    const href = a.getAttribute("href") ?? a.getAttributeNS(XLINK_NS, "href") ?? "";
    if (isRouterPath(href)) a.setAttribute("data-internal", "");
    else if (/^https?:/i.test(href)) {
      a.setAttribute("target", "_blank");
      a.setAttribute("rel", EXT_REL);
    }
  }
}

let instances = 0;
const ID_LISTS = new Set(["aria-labelledby", "aria-describedby"]);

/**
 * Ids prefixed once more per inserted drawing, with their references (`url(#…)`, `href="#…"`, the aria id
 * lists): the server prefixes by content, so the same chart twice on a page would share its ids.
 */
function prefixIds(root: Element): void {
  const prefix = `r${++instances}-`;
  const all = [root, ...Array.from(root.querySelectorAll("*"))];
  const ids = new Set<string>();
  for (const el of all) {
    if (el.id) {
      ids.add(el.id);
      el.id = prefix + el.id;
    }
  }
  if (!ids.size) return;
  const ref = (id: string) => (ids.has(id) ? prefix + id : id);
  for (const el of all) {
    for (const attr of Array.from(el.attributes)) {
      if (attr.localName === "id") continue;
      let value = attr.value.replace(/url\(\s*#([^)\s]+)\s*\)/g, (_, id: string) => `url(#${ref(id)})`);
      if (attr.localName === "href" && value.startsWith("#")) value = `#${ref(value.slice(1))}`;
      if (ID_LISTS.has(attr.localName)) value = value.split(/\s+/).map(ref).join(" ");
      if (value !== attr.value) attr.value = value;
    }
  }
}

/**
 * The SVG text as an element of this document, labelled for assistive technology (the root's own `<title>`,
 * else `label`), filtered once more (`filter`), its links decorated and its ids made unique on the page.
 * `null`: not an SVG document.
 */
export function svgElement(text: string, label: string): SVGSVGElement | null {
  const doc = new DOMParser().parseFromString(text, "image/svg+xml");
  const root = doc.documentElement;
  if (root.namespaceURI !== SVG_NS || root.localName !== "svg" || doc.getElementsByTagName("parsererror").length) return null;
  filter(root);
  decorateLinks(root);
  prefixIds(root);
  const title = Array.from(root.children)
    .find((c) => c.localName === "title")
    ?.textContent?.trim();
  root.setAttribute("role", "img");
  root.setAttribute("aria-label", title || label);
  root.setAttribute("style", "max-width: 100%; height: auto");
  return document.importNode(root, true) as unknown as SVGSVGElement;
}
