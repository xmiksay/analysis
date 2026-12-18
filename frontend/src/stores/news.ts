import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { NewsInput, NewsQuery, NewsSaved, NewsSummary, NewsView, TriageInput } from "@/api/types";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** A full item as a list row (tag objects → slugs, no article). */
export function toSummary(v: NewsView): NewsSummary {
  const { id, title, url, domain, summary, status, article_status, published_at, topics, created_at, updated_at } = v;
  return { id, title, url, domain, summary, status, article_status, published_at, topics, created_at, updated_at, tags: v.tags.map((t) => t.slug) };
}

const withoutWarnings = ({ warnings: _, ...view }: NewsSaved): NewsView => view;

export const useNewsStore = defineStore("news", () => {
  const list = pagedList((query: NewsQuery) => get("/api/news", { query }), (n) => n.id);
  const detail = ref<NewsView | null>(null);
  const latest = latestOnly();

  /** Also the polling refresh: the shown item stays until the new answer replaces it. */
  async function loadDetail(id: string): Promise<void> {
    if (detail.value?.id !== id) detail.value = null;
    await latest(get("/api/news/{id}", { params: { id } }), (n) => (detail.value = n));
  }

  /** A written item replaces its loaded list row (in place: scroll and loaded pages stay) and the open detail. */
  function apply(view: NewsView): void {
    if (list.items.value.some((n) => n.id === view.id)) {
      list.items.value = list.items.value.map((n) => (n.id === view.id ? toSummary(view) : n));
    }
    if (detail.value?.id === view.id) detail.value = view;
  }

  /** The triage: topics, tags and / or status in one write (a merge). */
  async function triage(id: string, body: TriageInput): Promise<NewsSaved> {
    const saved = await send("put", "/api/news/{id}/topics", { params: { id }, body });
    apply(withoutWarnings(saved));
    return saved;
  }

  /** The manual upsert by URL; `created`: the answer was 201 (200: the URL was already stored). */
  async function save(body: Patch<NewsInput> & { url: string }) {
    const { status, body: saved } = await sendStatus("put", "/api/news", { body });
    apply(withoutWarnings(saved));
    return { saved, created: status === 201 };
  }

  /** The article becomes `pending` again. */
  async function refetch(id: string): Promise<void> {
    apply(await send("post", "/api/news/{id}/refetch", { params: { id } }));
  }

  async function remove(id: string): Promise<void> {
    await send("delete", "/api/news/{id}", { params: { id } });
    list.items.value = list.items.value.filter((n) => n.id !== id);
    list.total.value = Math.max(0, list.total.value - 1);
    if (detail.value?.id === id) detail.value = null;
  }

  return { ...list, detail, loadDetail, triage, save, refetch, remove };
});
