import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type { Topic, TopicDetail } from "@/api/types";
import { buildTree } from "@/content/tree";
import { latestOnly } from "./paged";

/** The topic tree (sidebar, filters, titles by slug) and the open topic's detail. */
export const useTopicsStore = defineStore("topics", () => {
  const topics = ref<Topic[]>([]);
  const detail = ref<TopicDetail | null>(null);
  let loading: Promise<void> | null = null;

  /** Loads the tree once; `force` reloads it. */
  function load(force = false): Promise<void> {
    if (force) loading = null;
    loading ??= get("/api/topics").then(
      (page) => void (topics.value = page.items),
      (e: unknown) => {
        loading = null;
        throw e;
      },
    );
    return loading;
  }

  const tree = computed(() => buildTree(topics.value));
  const bySlug = computed(() => new Map(topics.value.map((t) => [t.slug, t])));
  const title = (slug: string) => bySlug.value.get(slug)?.title ?? slug;

  const latest = latestOnly();
  async function loadDetail(slug: string): Promise<void> {
    if (detail.value?.topic.slug !== slug) detail.value = null;
    await latest(get("/api/topics/{slug}", { params: { slug } }), (d) => (detail.value = d));
  }

  return { topics, detail, load, tree, bySlug, title, loadDetail };
});
