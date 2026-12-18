import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { FeedInput, FeedView, PollResult } from "@/api/types";
import type { Patch } from "@/forms/patch";

/** The space's feeds (never paginated): the feeds page, news filter options, feed names and the dashboard's feed errors. */
export const useFeedsStore = defineStore("feeds", () => {
  const feeds = ref<FeedView[]>([]);

  async function load(): Promise<void> {
    feeds.value = (await get("/api/feeds")).items;
  }

  const byId = computed(() => new Map(feeds.value.map((f) => [f.id, f])));
  const failing = computed(() => feeds.value.filter((f) => f.last_error));
  const label = (f: FeedView) => f.title || f.url;

  function put(feed: FeedView): void {
    const rest = feeds.value.filter((f) => f.id !== feed.id);
    feeds.value = [...rest, feed].sort((a, b) => a.url.localeCompare(b.url));
  }

  /** The upsert by `url`; `created`: the answer was 201 (200: a feed of this URL existed). */
  async function save(body: Patch<FeedInput> & { url: string }): Promise<{ saved: FeedView; created: boolean }> {
    const { status, body: saved } = await sendStatus("put", "/api/feeds", { body });
    put(saved);
    return { saved, created: status === 201 };
  }

  async function remove(id: string): Promise<void> {
    await send("delete", "/api/feeds/{id}", { params: { id } });
    feeds.value = feeds.value.filter((f) => f.id !== id);
  }

  /** Polls now; the feeds are reloaded after it (last poll, error, a feed disabled by `too_many_images`). */
  async function poll(id: string): Promise<PollResult> {
    const result = await send("post", "/api/feeds/{id}/poll", { params: { id } });
    await load().catch(() => undefined);
    return result;
  }

  return { feeds, load, byId, failing, label, save, remove, poll };
});
