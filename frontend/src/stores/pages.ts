import { defineStore } from "pinia";
import { ref } from "vue";
import { get, send } from "@/api/client";
import type { PageInput, PageView, ReviewInput, VersionSummary, VersionView } from "@/api/types";
import type { Patch } from "@/forms/patch";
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

  /** Upserts an overview page (`page` set) or the review; the answer is the new current version. */
  async function save(r: PageRef, body: Patch<PageInput> | Patch<ReviewInput>) {
    const saved = r.page
      ? await send("put", "/api/topics/{slug}/overview/{page}", { params: { slug: r.topic, page: r.page }, body })
      : await send("put", "/api/topics/{slug}/review", { params: { slug: r.topic }, body: body as Patch<ReviewInput> });
    const { warnings: _, ...view } = saved;
    current.value = view;
    return saved;
  }

  /** Only the page's position (no new version: summary and body are not sent). */
  async function setPosition(topic: string, page: string, position: number): Promise<void> {
    await send("put", "/api/topics/{slug}/overview/{page}", { params: { slug: topic, page }, body: { position } });
  }

  async function removePage(topic: string, page: string): Promise<void> {
    await send("delete", "/api/topics/{slug}/overview/{page}", { params: { slug: topic, page } });
    if (current.value?.topic === topic && current.value.slug === page) current.value = null;
  }

  return { current, versions, load, loadVersions, version, save, setPosition, removePage };
});
