import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { AnalysisSummary, NewsSummary, WorkQueue } from "@/api/types";

/** The home page's server state: work queue, untriaged news, recent analyses and news. */
export const useDashboardStore = defineStore("dashboard", () => {
  const queue = ref<WorkQueue | null>(null);
  const untriaged = ref<NewsSummary[]>([]);
  const analyses = ref<AnalysisSummary[]>([]);
  const news = ref<NewsSummary[]>([]);

  async function load(): Promise<void> {
    const [q, u, a, n] = await Promise.all([
      get("/api/work-queue"),
      get("/api/news", { query: { status: "new", sort: "published_asc", limit: 5 } }),
      get("/api/analyses", { query: { limit: 8 } }),
      get("/api/news", { query: { limit: 8 } }),
    ]);
    queue.value = q;
    untriaged.value = u.items;
    analyses.value = a.items;
    news.value = n.items;
  }

  return { queue, untriaged, analyses, news, load };
});
