import { postText } from "@/api/client";
import type { RenderKind } from "@/api/types";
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
 * (network, 4xx / 5xx) is not kept, so the next mount asks again.
 */
export function acquire(kind: RenderKind, source: string, space?: string): { promise: Promise<Rendered>; release: () => void } {
  const key = `${space ?? ""}\n${kind}\n${source}`;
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
    e.promise = postText("/api/render", { kind, source }, { accept: "image/svg+xml", signal: controller.signal, query }).then(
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
 * Draws one block into `el`: a loading line, then the SVG (the server's error box too, marked
 * `data-render-status="error"`); a failed request shows `failed` and unhides the block's source (`pre`), if `el`
 * holds one. Returns the cleanup: the answer is then ignored and an unshared request aborted. `space`: a followed
 * space whose shared text holds the block (its charts read that space's series).
 */
export function mountBlock(el: HTMLElement, kind: RenderKind, source: string, labels: BlockLabels, space?: string): () => void {
  const status = document.createElement("p");
  status.className = "text-sm text-slate-500";
  status.setAttribute("data-test", "render-status");
  status.textContent = labels.loading;
  el.append(status);
  el.removeAttribute("data-render-status");
  el.setAttribute("aria-busy", "true");
  const { promise, release } = acquire(kind, source, space);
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
export function hydrateBlocks(root: HTMLElement, labels: BlockLabels, space?: string): () => void {
  const cleanups: (() => void)[] = [];
  for (const el of Array.from(root.querySelectorAll<HTMLElement>("[data-render]"))) {
    const kind = el.dataset.render;
    if ((kind !== "chart" && kind !== "mermaid") || el.hasAttribute("data-render-status") || el.hasAttribute("aria-busy")) continue;
    cleanups.push(mountBlock(el, kind, el.querySelector("pre code")?.textContent ?? "", labels, space));
  }
  return () => cleanups.forEach((c) => c());
}
