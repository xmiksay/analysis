import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { Point, PointInput, PointsDeleted, PointsWritten, Series, SeriesCreate, SeriesInput, SeriesQuery, SyncStarted } from "@/api/types";
import { forgetCharts } from "@/markdown/blocks";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** Rows of the points table per request (older ones load on demand). */
export const POINTS_PAGE = 100;

/**
 * The series list, the open series with a page-wise table of its points, and the writes (docs/api/series.md).
 * Every write drops the client's cached charts (the server drops the space's at once).
 */
export const useSeriesStore = defineStore("series", () => {
  const list = pagedList((query: SeriesQuery) => get("/api/series", { query }), (s) => s.slug);
  const detail = ref<Series | null>(null);
  /** Bumped by every points write of a series: its shown charts draw again. */
  const revisions = ref<Record<string, number>>({});
  /** The open series' points, newest first; `more`: older ones exist. */
  const points = ref<{ slug: string; items: Point[]; more: boolean } | null>(null);
  const latest = latestOnly();
  const latestPoints = latestOnly();

  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.slug !== slug) detail.value = null;
    await latest(get("/api/series/{slug}", { params: { slug } }), (s) => (detail.value = s));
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

  /** Create only: a series of that slug exists → `409 exists`, nothing changed (the CSV import). */
  async function create(body: SeriesCreate): Promise<Series> {
    const created = await send("post", "/api/series", { body });
    forgetCharts();
    return created;
  }

  /** `created`: the upsert answered 201. */
  async function save(slug: string, body: Patch<SeriesInput>): Promise<{ saved: Series; created: boolean }> {
    const { status, body: saved } = await sendStatus("put", "/api/series/{slug}", { params: { slug }, body });
    forgetCharts();
    if (detail.value?.slug === slug || status === 201) detail.value = saved;
    list.items.value = list.items.value.map((s) => (s.slug === slug ? { ...s, ...saved } : s));
    return { saved, created: status === 201 };
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/series/{slug}", { params: { slug } });
    forgetCharts();
    const before = list.items.value.length;
    list.items.value = list.items.value.filter((s) => s.slug !== slug);
    if (list.items.value.length < before) list.total.value = Math.max(0, list.total.value - 1);
    if (detail.value?.slug === slug) detail.value = null;
    if (points.value?.slug === slug) points.value = null;
  }

  /** Links / unlinks one topic (idempotent, no read-modify-write of `topics`). */
  async function setTopic(slug: string, topic: string, on: boolean): Promise<void> {
    await send(on ? "put" : "delete", "/api/series/{slug}/topics/{topic}", { params: { slug, topic } });
  }

  /** A points write changed `slug`: its shown charts draw again. */
  function changed(slug: string): void {
    forgetCharts();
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

  /**
   * Starts a sync of the series' connector in the background (`202`; `backfill`: 10 years); a run in progress →
   * `409 sync_in_progress`, no connector → `422 connector_required`. Its outcome shows in the series' `sync`.
   */
  async function sync(slug: string, backfill: boolean): Promise<SyncStarted> {
    // The generated types know only 200 / 201 bodies; the 202 carries `SyncStarted`.
    return (await sendStatus("post", "/api/series/{slug}/sync", { params: { slug }, body: { backfill } })).body as unknown as SyncStarted;
  }

  /** The open series' last sync run (`synced_at`), read before a sync is started or refreshed. */
  const syncedAt = (slug: string) => (detail.value?.slug === slug ? (detail.value.sync?.synced_at ?? null) : null);

  /**
   * Reads the series again; when a sync run ended since `before` (its `synced_at` then), the run wrote points: its
   * charts draw again and its points table reloads.
   */
  async function reloadSynced(slug: string, before: string | null): Promise<void> {
    await loadDetail(slug);
    const after = syncedAt(slug);
    if (after && after !== before) {
      changed(slug);
      await loadPoints(slug);
    }
  }

  return {
    ...list,
    detail,
    revisions,
    points,
    loadDetail,
    loadPoints,
    create,
    save,
    remove,
    setTopic,
    writePoints,
    deletePoints,
    changed,
    sync,
    syncedAt,
    reloadSynced,
  };
});
