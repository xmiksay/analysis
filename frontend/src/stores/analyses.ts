import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { AnalysesQuery, AnalysisInput, AnalysisView } from "@/api/types";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

export const useAnalysesStore = defineStore("analyses", () => {
  const list = pagedList((query: AnalysesQuery) => get("/api/analyses", { query }), (a) => a.slug);
  const detail = ref<AnalysisView | null>(null);
  const latest = latestOnly();

  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.slug !== slug) detail.value = null;
    await latest(get("/api/analyses/{slug}", { params: { slug } }), (a) => (detail.value = a));
  }

  /** `created`: the upsert answered 201. */
  async function save(slug: string, body: Patch<AnalysisInput>) {
    const { status, body: saved } = await sendStatus("put", "/api/analyses/{slug}", { params: { slug }, body });
    const { warnings: _, ...view } = saved;
    detail.value = view;
    return { saved, created: status === 201 };
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/analyses/{slug}", { params: { slug } });
    if (detail.value?.slug === slug) detail.value = null;
  }

  return { ...list, detail, loadDetail, save, remove };
});
