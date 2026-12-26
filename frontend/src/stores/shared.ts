import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type {
  SharedAnalysesQuery,
  SharedAnalysis,
  SharedDigest,
  SharedNewsQuery,
  SharedPage,
  SharedTopicDetail,
  SharedTopics,
} from "@/api/types";
import { sameRun } from "@/content/digests";
import { latestOnly, pagedList, runList } from "./paged";

export const SHARED_ANALYSES_PAGE = 50;
export const SHARED_NEWS_PAGE = 50;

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

  const digest = ref<SharedDigest | null>(null);
  const latestDigest = latestOnly();
  async function loadDigest(space: string, run: string): Promise<void> {
    if (digest.value?.space.slug !== space || !sameRun(digest.value.run, run)) digest.value = null;
    await latestDigest(get("/api/shared/{space}/digests/{run}", { params: { space, run } }), (d) => (digest.value = d));
  }

  /** Whether the space shares its news with this one (a 404 = not shared); no endpoint carries the switch. */
  const sharesNews = (space: string): Promise<boolean> =>
    get("/api/shared/{space}/news", { params: { space }, query: { limit: 1 } }).then(
      () => true,
      () => false,
    );

  return { tree, title, loadTree, topic, loadTopic, page, loadPage, analysis, loadAnalysis, digest, loadDigest, sharesNews };
});

/**
 * A followed space's paged list (`space` travels with the query). Another space's list is cleared at once: the
 * previous space's items never show under this one while its answer is pending.
 */
function spaceList<T, Q extends { space: string }>(fetch: (query: Q & { offset: number; limit: number }) => Promise<{ items: T[]; total: number }>, key: (item: T) => string, limit: number) {
  const list = pagedList(fetch, key, limit);
  let space: string | null = null;

  function load(query: Q): Promise<void> {
    if (query.space !== space) {
      space = query.space;
      list.items.value = [];
      list.total.value = 0;
    }
    return list.load(query);
  }

  return { ...list, load };
}

/** A followed space's analyses. */
export const useSharedAnalysesStore = defineStore("sharedAnalyses", () =>
  spaceList(
    ({ space, ...query }: SharedAnalysesQuery & { space: string }) => get("/api/shared/{space}/analyses", { params: { space }, query }),
    (a) => a.slug,
    SHARED_ANALYSES_PAGE,
  ),
);

/** A followed space's shared news (phase 15), newest published first. */
export const useSharedNewsStore = defineStore("sharedNews", () =>
  spaceList(
    ({ space, ...query }: SharedNewsQuery & { space: string }) => get("/api/shared/{space}/news", { params: { space }, query }),
    (n) => n.id,
    SHARED_NEWS_PAGE,
  ),
);

/** A followed space's digests, newest run first; another space's list is cleared at once (as the analyses). */
export const useSharedDigestsStore = defineStore("sharedDigests", () => {
  let space = "";
  const list = runList((query) => get("/api/shared/{space}/digests", { params: { space }, query }));

  function load(of: string): Promise<void> {
    if (of !== space) {
      space = of;
      list.items.value = [];
      list.total.value = 0;
      list.hasMore.value = false;
    }
    return list.load();
  }

  return { ...list, load };
});
