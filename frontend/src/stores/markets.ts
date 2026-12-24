import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { SeriesSnapshot } from "@/api/types";

/**
 * The markets snapshots (`GET /api/series/snapshot` with sparklines): every series for the overview page, the pinned
 * ones for the dashboard. The server caches them; each view reads them again when it opens.
 */
export const useMarketsStore = defineStore("markets", () => {
  const overview = ref<SeriesSnapshot | null>(null);
  const pinned = ref<SeriesSnapshot | null>(null);

  async function loadOverview(): Promise<void> {
    overview.value = await get("/api/series/snapshot", { query: { spark: true } });
  }

  async function loadPinned(): Promise<void> {
    pinned.value = await get("/api/series/snapshot", { query: { pinned: true, spark: true } });
  }

  return { overview, pinned, loadOverview, loadPinned };
});
