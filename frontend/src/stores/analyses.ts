import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { AnalysesQuery, AnalysisView } from "@/api/types";
import { latestOnly, pagedList } from "./paged";

export const useAnalysesStore = defineStore("analyses", () => {
  const list = pagedList((query: AnalysesQuery) => get("/api/analyses", { query }));
  const detail = ref<AnalysisView | null>(null);
  const latest = latestOnly();

  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.slug !== slug) detail.value = null;
    await latest(get("/api/analyses/{slug}", { params: { slug } }), (a) => (detail.value = a));
  }

  return { ...list, detail, loadDetail };
});
