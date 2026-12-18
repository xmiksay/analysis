import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { NewsQuery, NewsView } from "@/api/types";
import { latestOnly, pagedList } from "./paged";

export const useNewsStore = defineStore("news", () => {
  const list = pagedList((query: NewsQuery) => get("/api/news", { query }), (n) => n.id);
  const detail = ref<NewsView | null>(null);
  const latest = latestOnly();

  /** Also the polling refresh: the shown item stays until the new answer replaces it. */
  async function loadDetail(id: string): Promise<void> {
    if (detail.value?.id !== id) detail.value = null;
    await latest(get("/api/news/{id}", { params: { id } }), (n) => (detail.value = n));
  }

  return { ...list, detail, loadDetail };
});
