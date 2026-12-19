import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { Point, PointInput, PointsDeleted, PointsWritten, Series, SeriesInput, SeriesQuery } from "@/api/types";
import { runBulk } from "@/forms/bulk";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** Rows of the points table per request (older ones load on demand). */
export const POINTS_PAGE = 100;

/**
 * The series list, the open series with a page-wise table of its points, the last point of listed / linked series,
 * and the writes (docs/api/series.md).
 */
export const useSeriesStore = defineStore("series", () => {
  const list = pagedList((query: SeriesQuery) => get("/api/series", { query }), (s) => s.slug);
  const detail = ref<Series | null>(null);
  /** The last point of a series shown in a list (`null`: it has none); the list items do not carry it. */
  const lasts = ref<Record<string, Point | null>>({});
  /** Bumped by every points write of a series: its charts draw from a new source (`chartSource`). */
  const revisions = ref<Record<string, number>>({});
  /** The open series' points, newest first; `more`: older ones exist. */
  const points = ref<{ slug: string; items: Point[]; more: boolean } | null>(null);
  const latest = latestOnly();
  const latestPoints = latestOnly();

  /** The list from its first page; the last points are fetched afresh for it. */
  async function load(query: SeriesQuery): Promise<void> {
    lasts.value = {};
    await list.load(query);
  }

  /** Fills `lasts` for the series not known yet, 4 requests at a time; a failed one stays unknown. */
  async function loadLasts(slugs: readonly string[]): Promise<void> {
    const missing = [...new Set(slugs)].filter((s) => !(s in lasts.value));
    await runBulk(missing, async (slug) => {
      const s = await get("/api/series/{slug}", { params: { slug } });
      lasts.value = { ...lasts.value, [slug]: s.last ?? null };
      return "done";
    });
  }

  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.slug !== slug) detail.value = null;
    await latest(get("/api/series/{slug}", { params: { slug } }), (s) => {
      detail.value = s;
      lasts.value = { ...lasts.value, [slug]: s.last ?? null };
    });
  }

  /** The latest page of the open series' points; `older` appends the page before the oldest one shown. */
  async function loadPoints(slug: string, older = false): Promise<void> {
    const shown = older && points.value?.slug === slug ? points.value.items : [];
    if (!older && points.value?.slug !== slug) points.value = null;
    // Bounds are inclusive: the oldest shown point comes back once more and is dropped.
    const to = shown.length ? shown[shown.length - 1]!.ts : undefined;
    const query = { to, limit: shown.length ? POINTS_PAGE + 1 : POINTS_PAGE };
    await latestPoints(get("/api/series/{slug}/points", { params: { slug }, query }), (page) => {
      const seen = new Set(shown.map((p) => p.ts));
      const fresh = page.points.filter((p) => !seen.has(p.ts)).reverse();
      points.value = { slug, items: [...shown, ...fresh], more: page.truncated };
    });
  }

  /** `created`: the upsert answered 201. */
  async function save(slug: string, body: Patch<SeriesInput>): Promise<{ saved: Series; created: boolean }> {
    const { status, body: saved } = await sendStatus("put", "/api/series/{slug}", { params: { slug }, body });
    if (detail.value?.slug === slug || status === 201) detail.value = saved;
    list.items.value = list.items.value.map((s) => (s.slug === slug ? { ...s, ...saved } : s));
    return { saved, created: status === 201 };
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/series/{slug}", { params: { slug } });
    const before = list.items.value.length;
    list.items.value = list.items.value.filter((s) => s.slug !== slug);
    if (list.items.value.length < before) list.total.value = Math.max(0, list.total.value - 1);
    if (detail.value?.slug === slug) detail.value = null;
    if (points.value?.slug === slug) points.value = null;
  }

  /** A points write changed `slug`: its last point, counts and charts are reloaded / redrawn. */
  function changed(slug: string): void {
    const rest = { ...lasts.value };
    delete rest[slug];
    lasts.value = rest;
    revisions.value = { ...revisions.value, [slug]: (revisions.value[slug] ?? 0) + 1 };
  }

  /** One request: 1–10 000 points (`importer.ts` batches more). */
  async function writePoints(slug: string, batch: PointInput[]): Promise<PointsWritten> {
    const written = await send("post", "/api/series/{slug}/points", { params: { slug }, body: { points: batch } });
    changed(slug);
    return written;
  }

  /** The points of the period (bounds inclusive, at least one given). */
  async function deletePoints(slug: string, from: string, to: string): Promise<PointsDeleted> {
    const deleted = await send("delete", "/api/series/{slug}/points", { params: { slug }, query: { from, to } });
    changed(slug);
    return deleted;
  }

  return { ...list, load, detail, lasts, revisions, points, loadLasts, loadDetail, loadPoints, save, remove, writePoints, deletePoints };
});
