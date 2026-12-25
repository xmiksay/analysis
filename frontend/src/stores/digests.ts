import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { DigestView } from "@/api/types";
import { sameRun } from "@/content/digests";
import { latestOnly, runList } from "./paged";

/** The space's run digests (docs/plan/digests.md → A): the timeline, newest run first, and one digest. Read-only but delete. */
export const useDigestsStore = defineStore("digests", () => {
  const list = runList((query) => get("/api/digests", { query }));
  const detail = ref<DigestView | null>(null);
  const latest = latestOnly();

  async function loadDetail(run: string): Promise<void> {
    if (!detail.value || !sameRun(detail.value.run, run)) detail.value = null;
    await latest(get("/api/digests/{run}", { params: { run } }), (d) => (detail.value = d));
  }

  async function remove(run: string): Promise<void> {
    await send("delete", "/api/digests/{run}", { params: { run } });
    if (detail.value && sameRun(detail.value.run, run)) detail.value = null;
    list.items.value = list.items.value.filter((d) => !sameRun(d.run, run));
  }

  return { ...list, detail, loadDetail, remove };
});
