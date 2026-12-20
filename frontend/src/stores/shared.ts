import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type { SharedAnalysesQuery, SharedAnalysis, SharedPage, SharedTopicDetail, SharedTopics } from "@/api/types";
import { latestOnly, pagedList } from "./paged";

export const SHARED_ANALYSES_PAGE = 50;

/** The reader views of a followed space (`/@{space}/…` over `/api/shared/{space}/…`, docs/api/spaces.md). */
export const useSharedStore = defineStore("shared", () => {
  /** The open space's topic tree (flat) and its name. */
  const tree = ref<SharedTopics | null>(null);
  const topic = ref<SharedTopicDetail | null>(null);
  const page = ref<SharedPage | null>(null);
  const analysis = ref<SharedAnalysis | null>(null);

  const latestTree = latestOnly();
  async function loadTree(space: string): Promise<void> {
    if (tree.value?.space.slug !== space) tree.value = null;
    await latestTree(get("/api/shared/{space}/topics", { params: { space } }), (t) => (tree.value = t));
  }

  const titles = computed(() => new Map((tree.value?.items ?? []).map((t) => [t.slug, t.title])));
  /** A topic's title in the open space, else its slug. */
  const title = (slug: string) => titles.value.get(slug) ?? slug;

  const latestTopic = latestOnly();
  async function loadTopic(space: string, slug: string): Promise<void> {
    if (topic.value?.space.slug !== space || topic.value.topic.slug !== slug) topic.value = null;
    await latestTopic(get("/api/shared/{space}/topics/{slug}", { params: { space, slug } }), (d) => (topic.value = d));
  }

  const latestPage = latestOnly();
  async function loadPage(space: string, slug: string, pageSlug: string): Promise<void> {
    const p = page.value;
    if (p?.space.slug !== space || p.topic !== slug || p.slug !== pageSlug) page.value = null;
    await latestPage(
      get("/api/shared/{space}/topics/{slug}/overview/{page}", { params: { space, slug, page: pageSlug } }),
      (d) => (page.value = d),
    );
  }

  const latestAnalysis = latestOnly();
  async function loadAnalysis(space: string, slug: string): Promise<void> {
    if (analysis.value?.space.slug !== space || analysis.value.slug !== slug) analysis.value = null;
    await latestAnalysis(get("/api/shared/{space}/analyses/{slug}", { params: { space, slug } }), (d) => (analysis.value = d));
  }

  return { tree, title, loadTree, topic, loadTopic, page, loadPage, analysis, loadAnalysis };
});

/**
 * A followed space's analyses list (`space` travels with the query). Another space's list is cleared at once:
 * the previous space's items never show under this one while its answer is pending.
 */
export const useSharedAnalysesStore = defineStore("sharedAnalyses", () => {
  const list = pagedList(
    ({ space, ...query }: SharedAnalysesQuery & { space: string }) => get("/api/shared/{space}/analyses", { params: { space }, query }),
    (a) => a.slug,
    SHARED_ANALYSES_PAGE,
  );
  let space: string | null = null;

  function load(query: SharedAnalysesQuery & { space: string }): Promise<void> {
    if (query.space !== space) {
      space = query.space;
      list.items.value = [];
      list.total.value = 0;
    }
    return list.load(query);
  }

  return { ...list, load };
});
