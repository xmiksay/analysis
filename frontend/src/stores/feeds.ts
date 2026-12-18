import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get } from "@/api/client";
import type { FeedView } from "@/api/types";

/** The space's feeds (never paginated): news filter options, feed names and the dashboard's feed errors. */
export const useFeedsStore = defineStore("feeds", () => {
  const feeds = ref<FeedView[]>([]);

  async function load(): Promise<void> {
    feeds.value = (await get("/api/feeds")).items;
  }

  const byId = computed(() => new Map(feeds.value.map((f) => [f.id, f])));
  const failing = computed(() => feeds.value.filter((f) => f.last_error));
  const label = (f: FeedView) => f.title || f.url;

  return { feeds, load, byId, failing, label };
});
