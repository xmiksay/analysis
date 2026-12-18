import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send, sendStatus } from "@/api/client";
import type { SourceInput, SourcesQuery, SourceView } from "@/api/types";
import type { Patch } from "@/forms/patch";
import { latestOnly, pagedList } from "./paged";

/** Source records: the stored ones ("load more") and the open domain's record or defaults. */
export const useSourcesStore = defineStore("sources", () => {
  const list = pagedList((query: SourcesQuery) => get("/api/sources", { query }), (s) => s.domain);
  const detail = ref<SourceView | null>(null);
  const latest = latestOnly();

  async function loadDetail(domain: string): Promise<void> {
    if (detail.value?.domain !== domain) detail.value = null;
    await latest(get("/api/sources/{domain}", { params: { domain } }), (s) => (detail.value = s));
  }

  function apply(saved: SourceView): void {
    list.items.value = list.items.value.map((s) => (s.domain === saved.domain ? saved : s));
    detail.value = saved;
  }

  /** A merge write (`null` resets a field to its default); `created`: the answer was 201. */
  async function save(domain: string, body: Patch<SourceInput>) {
    const { status, body: saved } = await sendStatus("put", "/api/sources/{domain}", { params: { domain }, body });
    apply(saved);
    return { saved, created: status === 201 };
  }

  /** Deletes the record: the domain has the defaults again. */
  async function remove(domain: string): Promise<void> {
    await send("delete", "/api/sources/{domain}", { params: { domain } });
    list.items.value = list.items.value.filter((s) => s.domain !== domain);
    await loadDetail(domain);
  }

  /** Every non-ignored item of the domain is fetched again; the number queued. */
  async function refetch(domain: string): Promise<number> {
    return (await send("post", "/api/sources/{domain}/refetch", { params: { domain } })).count;
  }

  return { ...list, detail, loadDetail, save, remove, refetch };
});
