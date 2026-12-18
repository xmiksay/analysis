import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { Topic, TopicDetail, TopicInput } from "@/api/types";
import type { Patch } from "@/forms/patch";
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

  /** Upserts a topic, then reloads the tree (a move or a new topic changes it); `created`: the answer was 201. */
  async function save(slug: string, body: Patch<TopicInput>) {
    const { status, body: saved } = await sendStatus("put", "/api/topics/{slug}", { params: { slug }, body });
    await load(true);
    return { saved, created: status === 201 };
  }

  /** Only the topic's position; the caller reloads the tree once after a run of these (`load(true)`). */
  async function setPosition(slug: string, position: number): Promise<void> {
    await send("put", "/api/topics/{slug}", { params: { slug }, body: { position } });
  }

  async function remove(slug: string): Promise<void> {
    await send("delete", "/api/topics/{slug}", { params: { slug } });
    if (detail.value?.topic.slug === slug) detail.value = null;
    await load(true);
  }

  return { topics, detail, load, tree, bySlug, title, loadDetail, save, setPosition, remove };
});
