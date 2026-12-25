import { postText } from "@/api/client";
import type { ChartLayout, RenderKind } from "@/api/types";
import { svgElement } from "./svg";

/** A drawn block: the server's sanitized SVG; `ok: false` = its error box (`X-Render-Status: error`). */
export type Rendered = { svg: string; ok: boolean };

/** Diagrams never change; charts follow their data, which the server caches for 60 s as well. */
const TTL: Record<RenderKind, number> = { chart: 60_000, mermaid: 3_600_000 };
/** Settled answers kept at most (count and SVG text length); the least recently used unused ones go first. */
const MAX_ENTRIES = 200;
const MAX_BYTES = 16 * 1024 * 1024;

interface Entry {
  kind: RenderKind;
  promise: Promise<Rendered>;
  controller: AbortController;
  /** Mounted blocks waiting for or showing this answer. */
  refs: number;
  settled: boolean;
  at: number;
  /** The answer's text length (0 while in flight). */
  bytes: number;
}

/** In least recently used order: a reuse moves its entry to the end. */
const cache = new Map<string, Entry>();
let bytes = 0;

function drop(key: string, e: Entry): void {
  if (cache.get(key) !== e) return;
  cache.delete(key);
  bytes -= e.bytes;
}

/** Forgets every answer (tests; a request in flight finishes for its own blocks). */
export function clearRenderCache(): void {
  cache.clear();
  bytes = 0;
}

/**
 * Forgets every chart: called after this client wrote a series (the server drops the space's charts then too),
 * so the next draw asks again. Blocks showing one keep it; a request in flight finishes for its own blocks.
 */
export function forgetCharts(): void {
  for (const [key, e] of cache) if (e.kind === "chart") drop(key, e);
}

function prune(): void {
  for (const [key, e] of cache) {
    if (cache.size <= MAX_ENTRIES && bytes <= MAX_BYTES) return;
    if (e.settled && e.refs === 0) drop(key, e);
  }
}

/**
 * The SVG of one block through `POST /api/render`: identical blocks share one request (and its answer for a
 * while). `release` when the block goes away: a request nobody waits for any more is aborted. A failed request
 * (network, 4xx / 5xx) is not kept, so the next mount asks again. `layout`: a chart's drawing (`narrow` for phones).
 */
export function acquire(kind: RenderKind, source: string, space?: string, layout: ChartLayout = "wide"): { promise: Promise<Rendered>; release: () => void } {
  const key = `${space ?? ""}\n${kind}\n${layout}\n${source}`;
  let entry = cache.get(key);
  if (entry?.settled && Date.now() - entry.at > TTL[kind]) {
    drop(key, entry);
    entry = undefined;
  }
  if (entry) {
    cache.delete(key);
    cache.set(key, entry);
  } else {
    const controller = new AbortController();
    const e: Entry = { kind, controller, refs: 0, settled: false, at: Date.now(), bytes: 0, promise: Promise.resolve({ svg: "", ok: false }) };
    const query = space ? { space } : undefined;
    const body = layout === "wide" ? { kind, source } : { kind, source, layout };
    e.promise = postText("/api/render", body, { accept: "image/svg+xml", signal: controller.signal, query }).then(
      ({ text, headers }) => {
        e.settled = true;
        e.at = Date.now();
        if (cache.get(key) === e) {
          e.bytes = text.length;
          bytes += e.bytes;
          prune();
        }
        return { svg: text, ok: headers.get("X-Render-Status") !== "error" };
      },
      (err: unknown) => {
        drop(key, e);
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
        drop(key, mine);
      }
    },
  };
}

/** The texts a block shows: its kind's name (the SVG's label without a title), loading, failure. */
export type BlockLabels = Record<RenderKind, string> & { loading: string; failed: string };

/**
 * A chart's two drawings and the viewport each shows at: the narrow one (larger labels, fewer ticks) below Tailwind's
 * `sm` (640 px), the wide one from it on. Whole class names: Tailwind only generates the ones spelled out here.
 */
export const CHART_LAYOUTS: readonly { layout: ChartLayout; className: string }[] = [
  { layout: "wide", className: "hidden sm:block" },
  { layout: "narrow", className: "sm:hidden" },
];

/**
 * Draws one block into `el`: a loading line, then the SVG (the server's error box too, marked
 * `data-render-status="error"`) — for a chart both drawings of `CHART_LAYOUTS`, each in a wrapper shown at its
 * viewport width; a failed request shows `failed` and unhides the block's source (`pre`), if `el` holds one. Returns
 * the cleanup: the answers are then ignored and unshared requests aborted. `space`: a followed space whose shared text
 * holds the block (its charts read that space's series).
 */
export function mountBlock(el: HTMLElement, kind: RenderKind, source: string, labels: BlockLabels, space?: string): () => void {
  const status = document.createElement("p");
  status.className = "text-sm text-slate-500";
  status.setAttribute("data-test", "render-status");
  status.textContent = labels.loading;
  el.append(status);
  el.removeAttribute("data-render-status");
  el.setAttribute("aria-busy", "true");
  const drawings = kind === "chart" ? CHART_LAYOUTS : null;
  const acquired = (drawings ?? [{ layout: "wide" as const }]).map((d) => acquire(kind, source, space, d.layout));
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
  void Promise.allSettled(acquired.map((a) => a.promise)).then((settled) => {
    if (gone) return;
    const drawn = settled.flatMap((s, i) => {
      const svg = s.status === "fulfilled" ? svgElement(s.value.svg, labels[kind]) : null;
      return s.status === "fulfilled" && svg ? [{ svg, ok: s.value.ok, layout: drawings?.[i] }] : [];
    });
    if (!drawn.length) return fail();
    status.remove();
    for (const { svg, layout } of drawn) {
      // A chart missing one drawing shows the other at every width, rather than failing as a whole.
      if (!layout || drawn.length < acquired.length) {
        el.append(svg);
        continue;
      }
      const box = document.createElement("div");
      box.className = layout.className;
      box.setAttribute("data-layout", layout.layout);
      box.append(svg);
      el.append(box);
    }
    done(drawn.every((d) => d.ok) ? "ok" : "error");
  });
  return () => {
    gone = true;
    acquired.forEach((a) => a.release());
  };
}

/** Fills every placeholder `renderMarkdown` left in `root` (`[data-render]` with its source in a hidden `pre`). */
export function hydrateBlocks(root: HTMLElement, labels: BlockLabels, space?: string): () => void {
  const cleanups: (() => void)[] = [];
  for (const el of Array.from(root.querySelectorAll<HTMLElement>("[data-render]"))) {
    const kind = el.dataset.render;
    if ((kind !== "chart" && kind !== "mermaid") || el.hasAttribute("data-render-status") || el.hasAttribute("aria-busy")) continue;
    cleanups.push(mountBlock(el, kind, el.querySelector("pre code")?.textContent ?? "", labels, space));
  }
  return () => cleanups.forEach((c) => c());
}
