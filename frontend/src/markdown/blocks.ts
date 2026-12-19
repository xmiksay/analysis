import { postText } from "@/api/client";
import type { RenderKind } from "@/api/types";

/** A drawn block: the server's sanitized SVG; `ok: false` = its error box (`X-Render-Status: error`). */
export type Rendered = { svg: string; ok: boolean };

/** Diagrams never change; charts follow their data, which the server caches for 60 s as well. */
const TTL: Record<RenderKind, number> = { chart: 60_000, mermaid: 3_600_000 };
/** Settled answers kept at most; the oldest unused go first. */
const MAX_ENTRIES = 200;

interface Entry {
  promise: Promise<Rendered>;
  controller: AbortController;
  /** Mounted blocks waiting for or showing this answer. */
  refs: number;
  settled: boolean;
  at: number;
}

const cache = new Map<string, Entry>();

/** Forgets every answer (tests; a request in flight finishes for its own blocks). */
export function clearRenderCache(): void {
  cache.clear();
}

function prune(): void {
  for (const [key, e] of cache) {
    if (cache.size <= MAX_ENTRIES) return;
    if (e.settled && e.refs === 0) cache.delete(key);
  }
}

/**
 * The SVG of one block through `POST /api/render`: identical blocks share one request (and its answer for a
 * while). `release` when the block goes away: a request nobody waits for any more is aborted. A failed request
 * (network, 4xx / 5xx) is not kept, so the next mount asks again.
 */
export function acquire(kind: RenderKind, source: string): { promise: Promise<Rendered>; release: () => void } {
  const key = `${kind}\n${source}`;
  let entry = cache.get(key);
  if (entry?.settled && Date.now() - entry.at > TTL[kind]) {
    cache.delete(key);
    entry = undefined;
  }
  if (!entry) {
    const controller = new AbortController();
    const e: Entry = { controller, refs: 0, settled: false, at: Date.now(), promise: Promise.resolve({ svg: "", ok: false }) };
    e.promise = postText("/api/render", { kind, source }, { accept: "image/svg+xml", signal: controller.signal }).then(
      ({ text, headers }) => {
        e.settled = true;
        e.at = Date.now();
        return { svg: text, ok: headers.get("X-Render-Status") !== "error" };
      },
      (err: unknown) => {
        if (cache.get(key) === e) cache.delete(key);
        throw err;
      },
    );
    cache.set(key, e);
    prune();
    entry = e;
  }
  const mine = entry;
  mine.refs++;
  let released = false;
  return {
    promise: mine.promise,
    release() {
      if (released) return;
      released = true;
      mine.refs--;
      if (mine.refs === 0 && !mine.settled) {
        mine.controller.abort();
        if (cache.get(key) === mine) cache.delete(key);
      }
    },
  };
}

const SVG_NS = "http://www.w3.org/2000/svg";

/**
 * The SVG text as an element of this document, labelled for assistive technology (its `<title>`, else `label`).
 * The server sanitized it already (docs/api/series.md → The SVG sanitizer); scripts, foreign content and event
 * handlers are dropped here once more as defence in depth. `null`: not an SVG document.
 */
export function svgElement(text: string, label: string): SVGSVGElement | null {
  const doc = new DOMParser().parseFromString(text, "image/svg+xml");
  const root = doc.documentElement;
  if (root.namespaceURI !== SVG_NS || root.localName !== "svg" || doc.getElementsByTagName("parsererror").length) return null;
  for (const el of Array.from(root.querySelectorAll("script, foreignObject, iframe"))) el.remove();
  for (const el of [root, ...Array.from(root.querySelectorAll("*"))]) {
    for (const attr of Array.from(el.attributes)) if (/^on/i.test(attr.name)) el.removeAttribute(attr.name);
  }
  const title = root.querySelector("title")?.textContent?.trim();
  root.setAttribute("role", "img");
  root.setAttribute("aria-label", title || label);
  root.setAttribute("style", "max-width: 100%; height: auto");
  return document.importNode(root, true) as unknown as SVGSVGElement;
}

/** The texts a block shows: its kind's name (the SVG's label without a title), loading, failure. */
export type BlockLabels = Record<RenderKind, string> & { loading: string; failed: string };

/**
 * Draws one block into `el`: a loading line, then the SVG (the server's error box too, marked
 * `data-render-status="error"`); a failed request shows `failed` and unhides the block's source (`pre`), if `el`
 * holds one. Returns the cleanup: the answer is then ignored and an unshared request aborted.
 */
export function mountBlock(el: HTMLElement, kind: RenderKind, source: string, labels: BlockLabels): () => void {
  const status = document.createElement("p");
  status.className = "text-sm text-slate-500";
  status.setAttribute("data-test", "render-status");
  status.textContent = labels.loading;
  el.append(status);
  el.setAttribute("aria-busy", "true");
  const { promise, release } = acquire(kind, source);
  let gone = false;
  const done = (state: string) => {
    el.removeAttribute("aria-busy");
    el.setAttribute("data-render-status", state);
  };
  const fail = () => {
    status.className = "error text-sm";
    status.setAttribute("role", "alert");
    status.textContent = labels.failed;
    el.querySelector("pre")?.removeAttribute("hidden");
    done("failed");
  };
  promise.then(
    (r) => {
      if (gone) return;
      const svg = svgElement(r.svg, labels[kind]);
      if (!svg) return fail();
      status.remove();
      el.append(svg);
      done(r.ok ? "ok" : "error");
    },
    () => {
      if (!gone) fail();
    },
  );
  return () => {
    gone = true;
    release();
  };
}

/** Fills every placeholder `renderMarkdown` left in `root` (`[data-render]` with its source in a hidden `pre`). */
export function hydrateBlocks(root: HTMLElement, labels: BlockLabels): () => void {
  const cleanups: (() => void)[] = [];
  for (const el of Array.from(root.querySelectorAll<HTMLElement>("[data-render]"))) {
    const kind = el.dataset.render;
    if ((kind !== "chart" && kind !== "mermaid") || el.hasAttribute("data-render-status") || el.hasAttribute("aria-busy")) continue;
    cleanups.push(mountBlock(el, kind, el.querySelector("pre code")?.textContent ?? "", labels));
  }
  return () => cleanups.forEach((c) => c());
}
