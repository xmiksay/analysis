import { defineStore } from "pinia";
import { ref } from "vue";
import { get } from "@/api/client";
import type { PageView, VersionSummary, VersionView } from "@/api/types";
import { latestOnly } from "./paged";

/** An overview page (`page` set) or a topic's review (`page` null). */
export type PageRef = { topic: string; page: string | null };

const key = (r: PageRef) => `${r.topic}/${r.page ?? ""}`;

/** The open overview page or review, its version list and the version bodies opened so far. */
export const usePagesStore = defineStore("pages", () => {
  const current = ref<PageView | null>(null);
  const versions = ref<VersionSummary[]>([]);
  /** Version bodies by id; versions never change. */
  const bodies = new Map<string, VersionView>();
  const latest = latestOnly();
  const latestVersions = latestOnly();

  async function load(r: PageRef): Promise<void> {
    if (current.value && key({ topic: current.value.topic, page: current.value.slug ?? null }) !== key(r)) {
      current.value = null;
    }
    const fetch = r.page
      ? get("/api/topics/{slug}/overview/{page}", { params: { slug: r.topic, page: r.page } })
      : get("/api/topics/{slug}/review", { params: { slug: r.topic } });
    await latest(fetch, (p) => (current.value = p));
  }

  async function loadVersions(r: PageRef): Promise<void> {
    const fetch = r.page
      ? get("/api/topics/{slug}/overview/{page}/versions", { params: { slug: r.topic, page: r.page } })
      : get("/api/topics/{slug}/review/versions", { params: { slug: r.topic } });
    await latestVersions(fetch, (v) => (versions.value = v.items));
  }

  async function version(r: PageRef, id: string): Promise<VersionView> {
    const cached = bodies.get(id);
    if (cached) return cached;
    const v = r.page
      ? await get("/api/topics/{slug}/overview/{page}/versions/{id}", { params: { slug: r.topic, page: r.page, id } })
      : await get("/api/topics/{slug}/review/versions/{id}", { params: { slug: r.topic, id } });
    bodies.set(id, v);
    return v;
  }

  return { current, versions, load, loadVersions, version };
});
